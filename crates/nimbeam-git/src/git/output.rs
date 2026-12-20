//! 会改动仓库的 `git` 命令的输出记录。
//!
//! 失败提示只显示一行原因，钩子和远端的完整输出保存在这里。命令一开始就记下，输出随到随记，
//! 开着的输出标签据此实时更新。记录只存在于内存中，进程退出后不再保留；地址中的凭据在写入前
//! 被替换。

use std::ffi::OsStr;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

/// 保留的命令数上限（条）。
const RECORD_LIMIT: usize = 200;
/// 每条命令保留的输出长度（字节）。
const TEXT_LIMIT: usize = 64 << 10;
/// 全部记录保留的长度（字节）：超过时从最早的一行起丢弃。
const LOG_LIMIT: usize = RECORD_LIMIT * TEXT_LIMIT;

struct Log {
    text: String,
    dropped: u64,
}

static LOG: Mutex<Log> = Mutex::new(Log {
    text: String::new(),
    dropped: 0,
});

type Listener = Box<dyn Fn() -> bool + Send>;
static LISTENERS: Mutex<Vec<Listener>> = Mutex::new(Vec::new());

/// 登记一个在记录有新内容时调用的 `listener`；返回 `false` 时不再调用。
pub fn on_output(listener: impl Fn() -> bool + Send + 'static) {
    let mut listeners = LISTENERS.lock().unwrap_or_else(PoisonError::into_inner);
    listeners.push(Box::new(listener));
}

fn append(text: &str) {
    if text.is_empty() {
        return;
    }
    {
        let mut log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
        log.text.push_str(text);
        let cut = trim_front(&mut log.text, LOG_LIMIT);
        log.dropped += cut as u64;
    }
    let mut listeners = LISTENERS.lock().unwrap_or_else(PoisonError::into_inner);
    listeners.retain(|listener| listener());
}

fn trim_front(text: &mut String, limit: usize) -> usize {
    if text.len() <= limit {
        return 0;
    }
    let over = text.len() - limit;
    let cut = (text.as_bytes()[over..].iter())
        .position(|&b| b == b'\n')
        .map_or(text.len(), |at| over + at + 1);
    text.drain(..cut);
    cut
}

fn separator() -> &'static str {
    let log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
    if log.text.is_empty() { "" } else { "\n" }
}

/// 记录在仓库 `root` 中运行 `git args` 的结果。
pub(super) fn record<S: AsRef<OsStr>>(root: &Path, args: &[S], code: Option<i32>, output: &[u8]) {
    let output = String::from_utf8_lossy(output).replace('\0', "");
    append(&format!(
        "{}{}",
        separator(),
        entry(root, args, code, &output)
    ));
}

pub(super) struct Live {
    pending: Vec<u8>,
    room: usize,
    written: bool,
}

pub(super) fn begin<S: AsRef<OsStr>>(root: &Path, args: &[S]) -> Arc<Mutex<Live>> {
    append(&format!("{}{}", separator(), header(root, args)));
    Arc::new(Mutex::new(Live {
        pending: Vec::new(),
        room: TEXT_LIMIT,
        written: false,
    }))
}

pub(super) fn feed(live: &Mutex<Live>, bytes: &[u8]) {
    let mut live = live.lock().unwrap_or_else(PoisonError::into_inner);
    if live.room == 0 {
        live.pending.clear();
        return;
    }
    live.pending.extend_from_slice(bytes);
    let Some(end) = (live.pending.iter()).rposition(|b| matches!(b, b'\n' | b'\r')) else {
        return;
    };
    let lines: Vec<u8> = live.pending.drain(..=end).collect();
    let text = live_text(&mut live, &lines);
    if !text.is_empty() {
        append(&text);
    }
}

fn live_text(live: &mut Live, bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).replace('\0', "");
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = redact(&text);
    if text.is_empty() || live.room == 0 {
        return String::new();
    }
    let mut end = text.len().min(live.room);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    live.room -= end;
    live.written = true;
    let mut shown = text[..end].to_owned();
    if end < text.len() {
        shown.push_str("...\n");
    }
    shown
}

pub(super) fn finish(live: &Mutex<Live>, code: Option<i32>, output: &[u8]) {
    let mut live = live.lock().unwrap_or_else(PoisonError::into_inner);
    let rest = std::mem::take(&mut live.pending);
    let mut text = if live.written || !rest.is_empty() {
        live_text(&mut live, &rest)
    } else {
        let output = String::from_utf8_lossy(output).replace('\0', "");
        let output = redact(output.trim_end());
        tail(&output, TEXT_LIMIT).to_owned()
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&status(code));
    text.push('\n');
    append(&text);
}

pub fn output_text() -> String {
    output_snapshot().0
}

pub fn output_snapshot() -> (String, u64) {
    let log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
    (log.text.clone(), log.dropped + log.text.len() as u64)
}

pub fn output_since(written: u64) -> Option<(String, u64)> {
    let log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
    let start = usize::try_from(written.checked_sub(log.dropped)?).ok()?;
    if written == 0 || start > log.text.len() || !log.text.is_char_boundary(start) {
        return None;
    }
    Some((
        log.text[start..].to_owned(),
        log.dropped + log.text.len() as u64,
    ))
}

fn header<S: AsRef<OsStr>>(root: &Path, args: &[S]) -> String {
    let args: Vec<_> = args.iter().map(|a| a.as_ref().to_string_lossy()).collect();
    let command = redact(&args.join(" "));
    format!("{}\n$ git {command}\n", root.display())
}

fn status(code: Option<i32>) -> String {
    match code {
        Some(code) => format!("Exit code: {code}"),
        None => "No exit code".to_owned(),
    }
}

fn entry<S: AsRef<OsStr>>(root: &Path, args: &[S], code: Option<i32>, output: &str) -> String {
    let output = redact(output.trim_end());
    let output = tail(&output, TEXT_LIMIT);
    let mut entry = header(root, args);
    if !output.is_empty() {
        entry.push_str(output);
        entry.push('\n');
    }
    entry.push_str(&status(code));
    entry.push('\n');
    entry
}

fn tail(text: &str, limit: usize) -> &str {
    let mut start = text.len().saturating_sub(limit);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// 把 `text` 中地址的用户信息（`scheme://用户:密码@主机` 的 `用户:密码`）替换为 `***`。
fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail.find(|c: char| c.is_whitespace() || c == '/');
        let authority = &tail[..end.unwrap_or(tail.len())];
        match authority.rfind('@') {
            Some(user) => {
                out.push_str("***");
                rest = &tail[user..];
            }
            None => rest = tail,
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests;
