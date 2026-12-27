//! 主程序这边：启动辅助进程，在后台线程里收发消息。
//!
//! 读和写各一个线程：主线程发消息只编码进待写的缓冲，辅助进程无响应时也不阻塞界面线程；收到的
//! 消息放进队列，并调用一次 `wake` 唤醒事件循环，主程序取完以后再收到消息才再次唤醒。辅助进程
//! 退出、读到结束时，读线程回收它。

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use winc_pty::protocol::{Decoder, FromHelper, Message, ToHelper};

#[derive(Default)]
struct Outbox {
    bytes: Vec<u8>,
    closed: bool,
}

#[derive(Default)]
struct Inbox {
    messages: VecDeque<FromHelper>,
    closed: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 和一个辅助进程的连接。
///
/// 丢弃连接时关闭辅助进程的 stdin，辅助进程挂断所有终端后退出。
pub struct Client {
    pid: u32,
    sender: Sender,
    inbox: Arc<Mutex<Inbox>>,
    woken: Arc<AtomicBool>,
    writer: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
}

/// 给辅助进程发消息的一端，可以在其他线程上使用。
#[derive(Clone)]
pub struct Sender(Arc<(Mutex<Outbox>, Condvar)>);

impl Sender {
    /// 发一条消息，见 [`Client::send`]。
    pub fn send(&self, message: &ToHelper) {
        let (outbox, ready) = &*self.0;
        let mut outbox = lock(outbox);
        if !outbox.closed {
            message.encode(&mut outbox.bytes);
            ready.notify_one();
        }
    }
}

/// [`Client::poll`] 的结果。
#[derive(Debug)]
pub enum Poll {
    /// 一条消息。
    Message(FromHelper),
    /// 暂时没有消息了。
    Empty,
    /// 辅助进程退出了，或者发来的数据不对，连接已经断开。
    Closed,
}

impl Client {
    /// 启动辅助进程并传递参数 `args`，收到消息时在读线程里调用 `wake`。
    pub fn start_with_args(
        program: &Path,
        args: &[&str],
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Client> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let mut child = command.spawn()?;
        let pid = child.id();
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing helper stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing helper stdout pipe"))?;

        let outbox = Arc::new((Mutex::new(Outbox::default()), Condvar::new()));
        let pending = Arc::clone(&outbox);
        let writer = thread::Builder::new()
            .name("terminal-helper-write".into())
            .spawn(move || write_messages(stdin, &pending))?;

        let inbox = Arc::new(Mutex::new(Inbox::default()));
        let woken = Arc::new(AtomicBool::new(false));
        let (received, flag) = (Arc::clone(&inbox), Arc::clone(&woken));
        let reader = thread::Builder::new()
            .name("terminal-helper-read".into())
            .spawn(move || {
                read_messages(stdout, &received, &flag, &wake);
                lock(&received).closed = true;
                if !flag.swap(true, Ordering::AcqRel) {
                    wake();
                }
                let _ = child.wait();
            })?;

        Ok(Client {
            pid,
            sender: Sender(outbox),
            inbox,
            woken,
            writer: Some(writer),
            reader: Some(reader),
        })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn send(&self, message: &ToHelper) {
        self.sender.send(message);
    }

    pub fn poll(&self) -> Poll {
        let take = || {
            let mut inbox = lock(&self.inbox);
            match inbox.messages.pop_front() {
                Some(message) => Poll::Message(message),
                None if inbox.closed => Poll::Closed,
                None => Poll::Empty,
            }
        };
        match take() {
            Poll::Empty => {
                self.woken.store(false, Ordering::Release);
                take()
            }
            other => other,
        }
    }

    // Closes helper stdin and waits for the helper process and reader thread to finish.
    pub fn stop(mut self) {
        self.close_outbox();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }

    fn close_outbox(&self) {
        let (outbox, ready) = &*self.sender.0;
        lock(outbox).closed = true;
        ready.notify_one();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.close_outbox();
    }
}

fn write_messages(mut stdin: impl Write, outbox: &(Mutex<Outbox>, Condvar)) {
    let (outbox, ready) = outbox;
    loop {
        let bytes = {
            let mut pending = lock(outbox);
            while pending.bytes.is_empty() && !pending.closed {
                pending = ready.wait(pending).unwrap_or_else(PoisonError::into_inner);
            }
            if pending.bytes.is_empty() {
                return;
            }
            std::mem::take(&mut pending.bytes)
        };
        if stdin
            .write_all(&bytes)
            .and_then(|()| stdin.flush())
            .is_err()
        {
            lock(outbox).closed = true;
            return;
        }
    }
}

fn read_messages(mut stdout: impl Read, inbox: &Mutex<Inbox>, woken: &AtomicBool, wake: &dyn Fn()) {
    let mut decoder = Decoder::default();
    let mut buf = vec![0; 64 << 10];
    loop {
        let n = match stdout.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        decoder.push(&buf[..n]);
        let mut batch = Vec::new();
        let result = loop {
            match decoder.next_message::<FromHelper>() {
                Ok(Some(message)) => batch.push(message),
                Ok(None) => break Ok(()),
                Err(error) => break Err(error),
            }
        };
        if batch.is_empty() && result.is_ok() {
            continue;
        }
        lock(inbox).messages.extend(batch);
        if let Err(error) = result {
            eprintln!("terminal helper: {error}");
            return;
        }
        if !woken.swap(true, Ordering::AcqRel) {
            wake();
        }
    }
}

#[cfg(test)]
mod tests;
