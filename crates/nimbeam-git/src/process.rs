//! 运行外部程序：写入标准输入，同时收集标准输出和标准错误；超时或取消时连同它启动的子进程
//! 一起终止。

use std::io::{self, Write};

use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

mod group;
mod pipe;

pub use group::Cancel;
#[cfg(all(test, unix))]
use group::Registration;
use group::{Group, spawn};
use pipe::Pipe;

/// 标准输出、标准错误各自允许收集的最大字节数（64 MiB，取自调参）。
///
/// 任一路超过该值即视为失败（[`RunError::TooLarge`]）并终止进程组，防止失控的程序耗尽内存。
pub const MAX_OUTPUT: usize = 64 << 20;

/// 程序的运行结果：退出状态和捕获的输出。
#[derive(Debug)]
pub struct Output {
    /// 程序的退出状态。
    pub status: ExitStatus,
    /// 标准输出的内容（字节）。
    pub stdout: Vec<u8>,
    /// 标准错误的内容（字节）；调用方没有把它设为 `Stdio::piped()` 时为空。
    pub stderr: Vec<u8>,
}

/// 运行外部程序时的失败原因。
#[derive(Debug)]
pub enum RunError {
    /// 无法启动程序（如找不到、没有执行权限），或无法获取退出状态。
    Spawn(io::Error),
    /// 超过限定时间仍未结束。
    Timeout,
    /// 输出超过了 [`MAX_OUTPUT`]。
    TooLarge,
    /// 已被 [`Cancel`] 取消。
    Cancelled,
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Spawn(e) => write!(f, "{e}"),
            RunError::Timeout => f.write_str("Timed out"),
            RunError::TooLarge => f.write_str("Too much output"),
            RunError::Cancelled => f.write_str("Cancelled"),
        }
    }
}

/// 运行 `command`，最多等待 `timeout`，返回退出状态和捕获的输出。
///
/// 标准输入不继承 winc 自己的；程序自成一个进程组，超时、取消、输出过多时终止整个进程组。
/// `command` 的工作目录在远端主机上时，命令在该主机上运行（见 [`run_remote`]）。
///
/// # Errors
///
/// 无法启动、超时、输出超过 [`MAX_OUTPUT`]、已取消时，分别返回 [`RunError::Spawn`]、
/// [`RunError::Timeout`]、[`RunError::TooLarge`]、[`RunError::Cancelled`]。
pub fn run(
    command: &mut Command,
    input: Vec<u8>,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<Output, RunError> {
    run_watched(command, input, timeout, cancel, None)
}

/// 命令运行途中每读到一段输出（标准输出或标准错误）就调用一次，在读取的线程上。
pub type Watch = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// 和 [`run`] 相同，另外把运行途中读到的输出随时交给 `watch`。
///
/// 在远端运行的命令结束后才取回输出，途中不调用 `watch`。
pub fn run_watched(
    command: &mut Command,
    input: Vec<u8>,
    timeout: Duration,
    cancel: &Cancel,
    watch: Option<Watch>,
) -> Result<Output, RunError> {
    let watch = [watch.clone(), watch];
    let feed = Feed::Once(input);
    let (status, [stdout, stderr]) =
        run_local(command, feed, timeout, cancel, watch, [Some(MAX_OUTPUT); 2]);
    Ok(Output {
        status: status?,
        stdout,
        stderr,
    })
}

/// 和 [`run`] 相同，只在本机运行，标准输出最多收集 `stdout_limit` 字节，超过时返回
/// [`RunError::TooLarge`]。
///
/// # Errors
///
/// 同 [`run`]。
pub fn run_limited(
    command: &mut Command,
    input: Vec<u8>,
    timeout: Duration,
    cancel: &Cancel,
    stdout_limit: usize,
) -> Result<Output, RunError> {
    let feed = Feed::Once(input);
    let limits = [Some(stdout_limit), Some(MAX_OUTPUT)];
    let (status, [stdout, stderr]) =
        run_local(command, feed, timeout, cancel, [None, None], limits);
    Ok(Output {
        status: status?,
        stdout,
        stderr,
    })
}

/// 流式写入子进程标准输入的回调。
pub type StdinWriter = Box<dyn FnOnce(&mut dyn Write) + Send>;
/// 流式消费子进程标准输出的回调。
pub type StdoutSink = Box<dyn FnMut(&[u8]) -> io::Result<()> + Send>;

/// 和 [`run`] 相同，但标准输入由 `stdin_writer` 流式写入、标准输出直接交给 `stdout_sink`
/// 消费，不把全文加载进内存。仅在本机运行，标准错误仍按 [`MAX_OUTPUT`] 捕获。
///
/// # Errors
///
/// 同 [`run`]；`stdout_sink` 返回错误时终止进程组并返回 [`RunError::Spawn`]。
pub fn run_streaming(
    command: &mut Command,
    stdin_writer: Option<StdinWriter>,
    stdout_sink: StdoutSink,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<(ExitStatus, Vec<u8>), RunError> {
    command
        .stdin(if stdin_writer.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped());
    let (mut child, registration) = spawn(command, cancel)?;
    let group = &registration.group;
    let deadline = Instant::now() + timeout;
    if let (Some(mut stdin), Some(write_fn)) = (child.stdin.take(), stdin_writer) {
        thread::spawn(move || {
            write_fn(&mut stdin);
        });
    }

    let (sender, stdout) = mpsc::channel();
    if let Some(pipe) = child.stdout.take() {
        let pipe = Pipe::new(pipe, group);
        thread::spawn(move || {
            let _ = sender.send(pipe.consume(stdout_sink));
        });
    } else {
        let _ = sender.send(Ok(()));
    }
    let stderr = pipe::capture(child.stderr.take(), group, None, Some(MAX_OUTPUT));
    let (status, stdout_res, stderr) = registration.finish(child, deadline, Some(stdout), stderr);
    if !matches!(status, Err(RunError::Cancelled | RunError::TooLarge))
        && let Some(Err(err)) = stdout_res
    {
        return Err(if err.kind() == io::ErrorKind::FileTooLarge {
            RunError::TooLarge
        } else {
            RunError::Spawn(err)
        });
    }
    Ok((status?, stderr))
}

/// 交给程序的标准输入。
pub enum Feed {
    /// 写入这些字节后关闭，为空时接空设备。
    Once(Vec<u8>),
    /// 写入这些字节后保持打开，直到程序结束或这次运行返回。读标准输入的一端读到结束，即可知道
    /// 本机一端的进程已经不在，例如经 `ssh` 或 `wsl.exe` 运行的命令在本机的进程被终止。
    Held(Vec<u8>),
}

/// 在本机运行命令，`watch` 依次对应标准输出和标准错误，返回退出状态和两路输出。
fn run_local(
    command: &mut Command,
    feed: Feed,
    timeout: Duration,
    cancel: &Cancel,
    watch: [Option<Watch>; 2],
    limits: [Option<usize>; 2],
) -> (Result<ExitStatus, RunError>, [Vec<u8>; 2]) {
    run_local_until(
        command,
        feed,
        || Instant::now() + timeout,
        cancel,
        watch,
        limits,
    )
}

/// 普通命令从启动后计时，已有截止时刻的请求沿用原时限。
fn run_local_until(
    command: &mut Command,
    feed: Feed,
    deadline: impl FnOnce() -> Instant,
    cancel: &Cancel,
    watch: [Option<Watch>; 2],
    limits: [Option<usize>; 2],
) -> (Result<ExitStatus, RunError>, [Vec<u8>; 2]) {
    let failed = |error| (Err(error), Default::default());
    let (input, held) = match feed {
        Feed::Once(input) => (input, false),
        Feed::Held(input) => (input, true),
    };
    let stdin = if input.is_empty() && !held {
        // 不继承 winc 自己的标准输入：从终端启动 winc 时，读标准输入的 hooks、凭据助手会一直
        // 等终端输入，直到超时。
        Stdio::null()
    } else {
        Stdio::piped()
    };
    command.stdin(stdin).stdout(Stdio::piped());
    let (mut child, registration) = match spawn(command, cancel) {
        Ok(pair) => pair,
        Err(error) => return failed(error),
    };
    let group = &registration.group;
    let deadline = deadline();

    // 保持标准输入打开的线程等它断开：这次运行返回时随之断开，线程关闭标准输入后结束。
    let (_hold, release) = held.then(mpsc::channel::<()>).unzip();
    if let Some(mut stdin) = child.stdin.take() {
        // 输入与每路输出各占一个线程：先写完输入再读输出会互相等待而锁死。
        // 程序没读完输入就退出（报错或根本不读输入）时，写入会失败；忽略该错误，结果以退出状态
        // 为准。
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
            if let Some(release) = release {
                let _ = release.recv();
            }
        });
    }
    let [stdout_watch, stderr_watch] = watch;
    let stdout = pipe::capture(child.stdout.take(), group, stdout_watch, limits[0]);
    let stderr = pipe::capture(child.stderr.take(), group, stderr_watch, limits[1]);
    let (status, stdout, stderr) = registration.finish(child, deadline, Some(stdout), stderr);
    (status, [stdout.unwrap_or_default(), stderr])
}

#[cfg(unix)]
pub fn exited_unreaped(pid: u32, block: bool) -> io::Result<bool> {
    let flags = libc::WEXITED | libc::WNOWAIT | if block { 0 } else { libc::WNOHANG };
    loop {
        let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
        // SAFETY: info 可写，WNOWAIT 不回收子进程。
        if unsafe { libc::waitid(libc::P_PID, pid, info.as_mut_ptr(), flags) } == 0 {
            // SAFETY: waitid 成功；未观察到退出时 si_pid 为零。
            return Ok(unsafe { info.assume_init_ref().si_pid() } != 0);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(all(test, unix))]
mod stream;
#[cfg(all(test, unix))]
use stream::{Stream, StreamError};
#[cfg(all(test, unix))]
mod tests;
