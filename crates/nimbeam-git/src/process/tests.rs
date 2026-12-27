//! 运行外部程序的测试：大输入输出不会死锁、超时会终止整个进程组、脱离进程组的子进程不阻塞
//! 返回、输出超过上限即停止。

use super::*;
use crate::test_util::scratch;

fn sh(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).stderr(Stdio::piped());
    command
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// 立即检查进程是否消失，被终止但尚未回收时每 20 毫秒重试一次，最多重试 50 次。
fn gone(pid: &str) -> bool {
    !alive(pid)
        || (0..50).any(|_| {
            thread::sleep(Duration::from_millis(20));
            !alive(pid)
        })
}

#[test]
fn large_input_and_output_do_not_deadlock() {
    let input = vec![b'x'; 1 << 20];
    let len = input.len();
    let output = run(&mut sh("cat"), input, Duration::from_secs(20)).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout.len(), len);

    let output = run(
        &mut sh("echo oops >&2; exit 3"),
        Vec::new(),
        Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(output.stderr, b"oops\n");
}

#[test]
fn timeouts_kill_the_whole_group() {
    let dir = scratch("timeout-group");
    let file = dir.join("pid");
    let mut command = sh(r#"sleep 30 & echo $! > "$0"; wait"#);
    let started = Instant::now();
    let result = run(command.arg(&file), Vec::new(), Duration::from_millis(300));
    assert!(matches!(result, Err(RunError::Timeout)), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(3));
    let pid = std::fs::read_to_string(&file).unwrap();
    assert!(gone(&pid), "孙进程也要杀掉");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn runaway_output_is_cut_off() {
    let result = run(
        Command::new("yes").arg("winc"),
        Vec::new(),
        Duration::from_secs(30),
    );
    assert!(matches!(result, Err(RunError::TooLarge)), "{result:?}");
}

#[test]
fn output_held_by_an_escaped_process_times_out() {
    // `set -m` 使后台任务自成进程组，终止程序的进程组时影响不到它，它仍占用输出管道。
    let dir = scratch("escaped");
    let pid = dir.join("pid");
    let mut command = Command::new("/bin/bash");
    command
        .args(["-c", r#"set -m; sleep 4 & echo $! > "$1""#, "bash"])
        .arg(&pid)
        .stderr(Stdio::piped());
    let started = Instant::now();
    let result = run(&mut command, Vec::new(), Duration::from_millis(400));
    let elapsed = started.elapsed();
    let escaped = std::fs::read_to_string(&pid).unwrap();
    let _ = Command::new("kill").args(["-9", escaped.trim()]).status();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(matches!(result, Err(RunError::Timeout)), "{result:?}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
}
