//! 运行外部程序：写入标准输入，同时收集标准输出和标准错误；超时时连同它启动的子进程
//! 一起终止。

use std::io::{self, Write};

use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

mod group;
mod pipe;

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
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Spawn(e) => write!(f, "{e}"),
            RunError::Timeout => f.write_str("Timed out"),
            RunError::TooLarge => f.write_str("Too much output"),
        }
    }
}

/// 运行 `command`，最多等待 `timeout`，返回退出状态和捕获的输出。
///
/// 标准输入不继承应用自己的；程序自成一个进程组，超时、输出过多时终止整个进程组。
///
/// # Errors
///
/// 无法启动、超时、输出超过 [`MAX_OUTPUT`] 时，分别返回 [`RunError::Spawn`]、
/// [`RunError::Timeout`]、[`RunError::TooLarge`]。
pub fn run(command: &mut Command, input: Vec<u8>, timeout: Duration) -> Result<Output, RunError> {
    run_local(command, input, timeout, MAX_OUTPUT)
}

/// 和 [`run`] 相同，没有标准输入，标准输出最多收集 `limit` 字节，超过时返回
/// [`RunError::TooLarge`]。
///
/// # Errors
///
/// 同 [`run`]。
pub fn run_limited(
    command: &mut Command,
    timeout: Duration,
    limit: usize,
) -> Result<Output, RunError> {
    run_local(command, Vec::new(), timeout, limit)
}

/// 流式消费子进程标准输出的回调。
pub type StdoutSink = Box<dyn FnMut(&[u8]) -> io::Result<()> + Send>;

/// 和 [`run`] 相同，没有标准输入，标准输出直接交给 `stdout_sink` 消费，不把全文加载进内存。
/// 标准错误仍按 [`MAX_OUTPUT`] 捕获。
///
/// # Errors
///
/// 同 [`run`]；`stdout_sink` 返回错误时终止进程组并返回 [`RunError::Spawn`]。
pub fn run_streaming(
    command: &mut Command,
    stdout_sink: StdoutSink,
    timeout: Duration,
) -> Result<(ExitStatus, Vec<u8>), RunError> {
    command.stdin(Stdio::null()).stdout(Stdio::piped());
    let (mut child, registration) = spawn(command)?;
    let group = &registration.group;
    let deadline = Instant::now() + timeout;

    let (sender, stdout) = mpsc::channel();
    if let Some(pipe) = child.stdout.take() {
        let pipe = Pipe::new(pipe, group);
        thread::spawn(move || {
            let _ = sender.send(pipe.consume(stdout_sink));
        });
    } else {
        let _ = sender.send(Ok(()));
    }
    let stderr = pipe::capture(child.stderr.take(), group, MAX_OUTPUT);
    let (status, stdout_res, stderr) = registration.finish(child, deadline, Some(stdout), stderr);
    if !matches!(status, Err(RunError::TooLarge))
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

/// 运行命令，`limit` 是标准输出最多收集的字节数。
fn run_local(
    command: &mut Command,
    input: Vec<u8>,
    timeout: Duration,
    limit: usize,
) -> Result<Output, RunError> {
    let stdin = if input.is_empty() {
        // 不继承应用自己的标准输入：从终端启动时，读标准输入的 hooks、凭据助手会一直等终端
        // 输入，直到超时。
        Stdio::null()
    } else {
        Stdio::piped()
    };
    command.stdin(stdin).stdout(Stdio::piped());
    let (mut child, registration) = spawn(command)?;
    let group = &registration.group;
    let deadline = Instant::now() + timeout;
    if let Some(mut stdin) = child.stdin.take() {
        // 输入与每路输出各占一个线程：先写完输入再读输出会互相等待而锁死。
        // 程序没读完输入就退出（报错或根本不读输入）时，写入会失败；忽略该错误，结果以退出状态
        // 为准。
        thread::spawn(move || stdin.write_all(&input));
    }
    let stdout = pipe::capture(child.stdout.take(), group, limit);
    let stderr = pipe::capture(child.stderr.take(), group, MAX_OUTPUT);
    let (status, stdout, stderr) = registration.finish(child, deadline, Some(stdout), stderr);
    Ok(Output {
        status: status?,
        stdout: stdout.unwrap_or_default(),
        stderr,
    })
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
mod tests;
