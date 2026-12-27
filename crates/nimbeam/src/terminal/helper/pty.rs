//! 伪终端和子进程：打开伪终端、fork 出 shell、读写、改尺寸、挂断、回收，以及 `poll` 和 SIGCHLD。
//!
//! 整个 crate 中 Unix 上只有本模块用到 `unsafe`。辅助进程是单线程的，fork 之后子进程里只调用异步
//! 信号安全的函数（`setsid`、`ioctl`、`dup2`、`chdir`、`execve`、`write`、`_exit`），要用的字符串
//! 都在 fork 之前准备好。

// 伪终端、fork 和信号处理只能调用 libc。
#![allow(unsafe_code)]

use std::ffi::{CString, OsStr};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicI32, Ordering};

use winc_pty::protocol::Size;

/// 进程号；shell 是会话首进程，进程组号与 shell 的进程号相同。
pub type Pid = libc::pid_t;

/// 没有 `$SHELL`、用户数据库中也没有登录 shell 时使用的 shell（`/bin/sh`）。
pub const FALLBACK_SHELL: &[u8] = b"/bin/sh";

/// 家目录对应的环境变量名（`HOME`；Windows 上改用 `USERPROFILE`）。
pub const HOME: &[u8] = b"HOME";

/// 一个伪终端和在其中的进程组。
pub struct Pty {
    /// 主端的描述符，读写和改尺寸都通过它。
    master: OwnedFd,
    /// 子进程（shell）的进程号；该子进程也是会话和进程组的首进程。
    pid: libc::pid_t,
}

/// 要启动的程序及其参数、工作目录、环境和伪终端尺寸。
pub struct Command<'a> {
    /// 程序的路径（已经在 `PATH` 里找好）。
    pub program: &'a [u8],
    /// 程序名（`argv[0]`），登录 shell 前面带 `-`。
    pub argv0: &'a [u8],
    /// 参数，不含 `argv[0]`（程序名）。
    pub args: &'a [Vec<u8>],
    /// 工作目录。
    pub cwd: &'a [u8],
    /// 无法进入工作目录时是否启动失败。为假时留在辅助进程的目录里启动。
    pub require_cwd: bool,
    /// 环境变量，每项是（键，值）。
    pub env: &'a [(Vec<u8>, Vec<u8>)],
    /// 伪终端的初始尺寸。
    pub size: Size,
}

fn cstring(bytes: &[u8]) -> io::Result<CString> {
    CString::new(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "argument contains NUL"))
}

/// 系统调用返回负数时转成 `std::io::Error`，否则原样返回。
fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

/// 把协议里的尺寸转换成 `winsize`：`width`、`height` 对应 `ws_xpixel`、`ws_ypixel`（像素）。
fn winsize(size: Size) -> libc::winsize {
    libc::winsize {
        ws_row: size.rows,
        ws_col: size.cols,
        ws_xpixel: size.width,
        ws_ypixel: size.height,
    }
}

/// 告诉终端驱动输入是 UTF-8（`IUTF8`）。
fn set_utf8(fd: RawFd) -> io::Result<()> {
    // SAFETY: termios is a plain C struct initialized by tcgetattr.
    let mut termios: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: fd is an open terminal and termios points to a local struct.
    check(unsafe { libc::tcgetattr(fd, &mut termios) })?;
    termios.c_iflag |= libc::IUTF8;
    // SAFETY: fd is an open terminal and termios was populated by tcgetattr.
    check(unsafe { libc::tcsetattr(fd, libc::TCSANOW, &termios) })?;
    Ok(())
}

/// 设置描述符的 close-on-exec 标志和非阻塞标志。
fn set_flags(fd: RawFd, cloexec: bool, nonblock: bool) -> io::Result<()> {
    // SAFETY: fd is a valid open descriptor and fcntl only updates its flags.
    unsafe {
        if cloexec {
            let flags = check(libc::fcntl(fd, libc::F_GETFD))?;
            check(libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC))?;
        }
        if nonblock {
            let flags = check(libc::fcntl(fd, libc::F_GETFL))?;
            check(libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK))?;
        }
    }
    Ok(())
}

/// 启动失败且错误码是内核内部错误码时的最多重试次数（次，取自调参）。
const SPAWN_RETRIES: u32 = 5;

impl Pty {
    /// 打开伪终端，在其中启动 `command`。
    pub fn spawn(command: &Command<'_>) -> io::Result<Pty> {
        let mut tries = 0;
        loop {
            match Self::spawn_once(command) {
                Err(e) if tries < SPAWN_RETRIES && e.raw_os_error().is_some_and(|c| c < 0) => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(5 * u64::from(tries)));
                }
                result => return result,
            }
        }
    }

    fn spawn_once(command: &Command<'_>) -> io::Result<Pty> {
        let program = cstring(command.program)?;
        let mut argv = vec![cstring(command.argv0)?];
        for arg in command.args {
            argv.push(cstring(arg)?);
        }
        let mut env = Vec::with_capacity(command.env.len());
        for (key, value) in command.env {
            let mut entry = key.clone();
            entry.push(b'=');
            entry.extend_from_slice(value);
            env.push(cstring(&entry)?);
        }
        let cwd = cstring(command.cwd)?;
        let argv_ptrs: Vec<*const libc::c_char> = argv
            .iter()
            .map(|s| s.as_ptr())
            .chain(std::iter::once(std::ptr::null()))
            .collect();
        let env_ptrs: Vec<*const libc::c_char> = env
            .iter()
            .map(|s| s.as_ptr())
            .chain(std::iter::once(std::ptr::null()))
            .collect();

        let mut master: RawFd = -1;
        let mut slave: RawFd = -1;
        let mut size = winsize(command.size);
        // SAFETY: out pointers and winsize point to valid locals.
        check(unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        })?;
        // SAFETY: openpty returned two newly opened descriptors owned exclusively here.
        let (master, slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        set_flags(master.as_raw_fd(), true, false)?;
        set_flags(slave.as_raw_fd(), true, false)?;
        set_utf8(slave.as_raw_fd())?;

        let mut pipe = [0; 2];
        // SAFETY: pipe points to a 2-element local array.
        check(unsafe { libc::pipe(pipe.as_mut_ptr()) })?;
        // SAFETY: pipe returned two newly opened descriptors owned exclusively here.
        let (error_read, error_write) =
            unsafe { (OwnedFd::from_raw_fd(pipe[0]), OwnedFd::from_raw_fd(pipe[1])) };
        set_flags(error_read.as_raw_fd(), true, false)?;
        set_flags(error_write.as_raw_fd(), true, false)?;

        // SAFETY: helper process is single-threaded and child calls only async-signal-safe functions.
        let pid = unsafe { libc::fork() };
        if pid < 0 {
            return Err(io::Error::last_os_error());
        }
        if pid == 0 {
            // SAFETY: child process with descriptors and NUL-terminated arrays prepared before fork.
            unsafe {
                child(
                    slave.as_raw_fd(),
                    error_write.as_raw_fd(),
                    &cwd,
                    command.require_cwd,
                    &program,
                    &argv_ptrs,
                    &env_ptrs,
                )
            }
        }

        drop(slave);
        drop(error_write);
        let mut errno = [0u8; 4];
        let read = read_full(error_read.as_raw_fd(), &mut errno);
        if read == 4 {
            let mut status = 0;
            // SAFETY: pid is the child returned by fork and has not been reaped yet.
            unsafe { libc::waitpid(pid, &mut status, 0) };
            let error = io::Error::from_raw_os_error(i32::from_ne_bytes(errno));
            let cwd = Path::new(OsStr::from_bytes(command.cwd));
            if command.require_cwd && !cwd.is_dir() {
                let message = format!("{}: {error}", cwd.display());
                return Err(io::Error::new(error.kind(), message));
            }
            return Err(error);
        }
        set_flags(master.as_raw_fd(), false, true)?;
        Ok(Pty { master, pid })
    }

    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        // SAFETY: buf pointer and length come from a valid mutable slice.
        let n = unsafe { libc::read(self.fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n >= 0 {
            return Ok(n as usize);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EIO) => Ok(0),
            _ => Err(error),
        }
    }

    pub fn write(&self, buf: &[u8]) -> io::Result<usize> {
        // SAFETY: buf pointer and length come from a valid slice.
        let n = unsafe { libc::write(self.fd(), buf.as_ptr().cast(), buf.len()) };
        if n >= 0 {
            Ok(n as usize)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn resize(&self, size: Size) {
        let size = winsize(size);
        // SAFETY: TIOCSWINSZ reads the local winsize struct.
        unsafe { libc::ioctl(self.fd(), libc::TIOCSWINSZ, &size) };
    }

    pub fn hang_up(&self) {
        self.signal(libc::SIGHUP);
    }

    pub fn kill(&self, reaped: bool) {
        if reaped {
            if !taken_over(self.pid, None) {
                self.signal_group_only(libc::SIGKILL);
            }
        } else {
            self.signal(libc::SIGKILL);
        }
    }

    pub fn signal(&self, signal: libc::c_int) {
        // SAFETY: self.pid is positive so -self.pid targets only this process group.
        unsafe {
            libc::kill(-self.pid, signal);
            libc::kill(self.pid, signal);
        }
    }

    pub fn hang_up_group(&self) {
        self.signal_group_only(libc::SIGHUP);
    }

    pub fn signal_group_only(&self, signal: libc::c_int) {
        signal_group(self.pid, signal);
    }

    pub fn try_wait(&self) -> Option<(i32, Option<u8>)> {
        let mut status = 0;
        // SAFETY: waits non-blockingly for self.pid with local status output.
        let pid = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) };
        if pid != self.pid {
            return None;
        }
        Some(if libc::WIFEXITED(status) {
            (libc::WEXITSTATUS(status), None)
        } else if libc::WIFSIGNALED(status) {
            let signal = libc::WTERMSIG(status);
            (128 + signal, u8::try_from(signal).ok())
        } else {
            (0, None)
        })
    }

    pub fn foreground_group(&self) -> Option<libc::pid_t> {
        // SAFETY: tcgetpgrp only queries the valid master terminal descriptor.
        let pgid = unsafe { libc::tcgetpgrp(self.fd()) };
        (pgid > 0 && pgid != self.pid).then_some(pgid)
    }

    pub fn foreground(&self) -> Option<(libc::pid_t, String)> {
        // SAFETY: tcgetpgrp only queries the valid master terminal descriptor.
        let pgid = unsafe { libc::tcgetpgrp(self.fd()) };
        if pgid <= 0 {
            return None;
        }
        process_name(pgid).map(|name| (pgid, name))
    }

    pub fn session(&self) -> Pid {
        self.pid
    }

    pub fn fd(&self) -> RawFd {
        self.master.as_raw_fd()
    }
}

pub fn hang_up_job(job: Pid) {
    signal_group(job, libc::SIGHUP);
}

pub fn kill_job(job: Pid, session: Option<Pid>) {
    if session.is_none_or(|session| !taken_over(job, Some(session))) {
        signal_group(job, libc::SIGKILL);
    }
}

fn taken_over(pgid: libc::pid_t, session: Option<libc::pid_t>) -> bool {
    // SAFETY: getsid only queries the kernel for pgid's session id.
    let sid = unsafe { libc::getsid(pgid) };
    sid > 0 && session != Some(sid)
}

pub fn job_alive(job: Pid) -> bool {
    group_alive(job)
}

pub fn signal_group(pgid: libc::pid_t, signal: libc::c_int) {
    // SAFETY: pgid is positive so -pgid targets only that process group.
    unsafe {
        libc::kill(-pgid, signal);
    }
}

pub fn group_alive(pgid: libc::pid_t) -> bool {
    // SAFETY: signal 0 only checks whether process group pgid exists.
    unsafe { libc::kill(-pgid, 0) == 0 }
}

pub fn user_shell(_env: &[(Vec<u8>, Vec<u8>)]) -> Option<Vec<u8>> {
    // SAFETY: helper is single-threaded and copies pw_shell immediately after null checks.
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_shell.is_null() {
            return None;
        }
        let shell = std::ffi::CStr::from_ptr((*entry).pw_shell).to_bytes();
        (!shell.is_empty()).then(|| shell.to_vec())
    }
}

#[cfg(target_os = "macos")]
fn process_name(pid: libc::pid_t) -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: buf is a valid local byte array of length 256.
    let n = unsafe { libc::proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

#[cfg(not(target_os = "macos"))]
fn process_name(pid: libc::pid_t) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end().to_string())
}

fn read_full(fd: RawFd, buf: &mut [u8]) -> usize {
    let mut done = 0;
    while done < buf.len() {
        // SAFETY: remaining slice pointer and length are valid.
        let n = unsafe { libc::read(fd, buf[done..].as_mut_ptr().cast(), buf.len() - done) };
        if n > 0 {
            done += n as usize;
        } else if n == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
    done
}

unsafe fn child(
    slave: RawFd,
    error: RawFd,
    cwd: &CString,
    require_cwd: bool,
    program: &CString,
    argv: &[*const libc::c_char],
    env: &[*const libc::c_char],
) -> ! {
    // SAFETY: all calls are async-signal-safe and use pointers prepared before fork.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
        for signal in [
            libc::SIGPIPE,
            libc::SIGCHLD,
            libc::SIGINT,
            libc::SIGQUIT,
            libc::SIGTERM,
            libc::SIGHUP,
            libc::SIGTSTP,
            libc::SIGTTIN,
            libc::SIGTTOU,
        ] {
            libc::signal(signal, libc::SIG_DFL);
        }

        libc::setsid();
        libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
        for fd in 0..3 {
            libc::dup2(slave, fd);
        }
        if slave > 2 {
            libc::close(slave);
        }
        if libc::chdir(cwd.as_ptr()) == 0 || !require_cwd {
            libc::execve(program.as_ptr(), argv.as_ptr(), env.as_ptr());
        }

        let errno = *errno_location();
        let bytes = errno.to_ne_bytes();
        libc::write(error, bytes.as_ptr().cast(), bytes.len());
        libc::_exit(127);
    }
}

#[cfg(target_os = "macos")]
unsafe fn errno_location() -> *mut libc::c_int {
    // SAFETY: __error returns the calling thread's errno pointer.
    unsafe { libc::__error() }
}

#[cfg(not(target_os = "macos"))]
unsafe fn errno_location() -> *mut libc::c_int {
    // SAFETY: __errno_location returns the calling thread's errno pointer.
    unsafe { libc::__errno_location() }
}

pub fn close_inherited_on_exec() -> usize {
    let dir = if cfg!(target_os = "linux") {
        "/proc/self/fd"
    } else {
        "/dev/fd"
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let fds: Vec<RawFd> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|&fd| fd > 2)
        .collect();
    fds.into_iter()
        .filter(|&fd| set_flags(fd, true, false).is_ok())
        .count()
}

static CHILD_PIPE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_child(_: libc::c_int) {
    let fd = CHILD_PIPE.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: write is async-signal-safe on the non-blocking self-pipe.
        unsafe { libc::write(fd, [0u8].as_ptr().cast(), 1) };
    }
}

pub fn child_signals() -> io::Result<OwnedFd> {
    let mut pipe = [0; 2];
    // SAFETY: pipe writes two descriptors into the local array.
    check(unsafe { libc::pipe(pipe.as_mut_ptr()) })?;
    for fd in pipe {
        set_flags(fd, true, true)?;
    }
    CHILD_PIPE.store(pipe[1], Ordering::Relaxed);
    // SAFETY: on_child only calls async-signal-safe write and SA_SIGINFO is unset.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_child as *const () as usize;
        action.sa_flags = libc::SA_RESTART | libc::SA_NOCLDSTOP;
        libc::sigemptyset(&mut action.sa_mask);
        check(libc::sigaction(
            libc::SIGCHLD,
            &action,
            std::ptr::null_mut(),
        ))?;
        Ok(OwnedFd::from_raw_fd(pipe[0]))
    }
}

pub fn drain(fd: RawFd) {
    let mut buf = [0u8; 64];
    // SAFETY: fd is non-blocking and buf is a valid local array.
    while unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
}

pub fn poll(fds: &mut [libc::pollfd], timeout: i32) -> io::Result<usize> {
    // SAFETY: fds pointer and length match the mutable slice.
    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
    if n >= 0 {
        return Ok(n as usize);
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::Interrupted {
        Ok(0)
    } else {
        Err(error)
    }
}

pub fn read_stdin(buf: &mut [u8]) -> io::Result<usize> {
    loop {
        // SAFETY: buf pointer and length come from a valid mutable slice.
        let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
        if n >= 0 {
            return Ok(n as usize);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}
