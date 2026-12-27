//! 输出管道等待数据时同时等待停止信号，脱离进程组的写端不会阻止读取线程退出。

use std::io::{self, Read};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::thread;

#[cfg(windows)]
pub(super) use crate::local::pipe::PipeStop;
#[cfg(unix)]
use std::os::fd::AsRawFd as PipeHandle;
#[cfg(windows)]
use std::os::windows::io::AsHandle as PipeHandle;

#[cfg(unix)]
#[derive(Debug)]
pub(super) struct PipeStop {
    reader: io::PipeReader,
    writer: std::sync::Mutex<Option<io::PipeWriter>>,
}

#[cfg(unix)]
impl PipeStop {
    pub(super) fn new() -> io::Result<Self> {
        let (reader, writer) = io::pipe()?;
        Ok(Self {
            reader,
            writer: std::sync::Mutex::new(Some(writer)),
        })
    }

    pub(super) fn stop(&self) {
        // 关闭唯一的写端，所有正在等待和随后开始等待的读者都会看到挂断。
        self.writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }

    fn read(&self, reader: &mut (impl Read + PipeHandle), buf: &mut [u8]) -> io::Result<usize> {
        let pollfd = |fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut fds = [pollfd(reader.as_raw_fd()), pollfd(self.reader.as_raw_fd())];
        // SAFETY: 数组包含两个有效的 pollfd，调用期间两个读端一直有效。
        match unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } {
            -1 => Err(io::Error::last_os_error()),
            _ if fds[1].revents != 0 => Ok(0),
            _ => reader.read(buf),
        }
    }
}

pub(super) struct Pipe<R> {
    reader: R,
    group: Arc<super::Group>,
}

impl<R> Pipe<R> {
    pub(super) fn new(reader: R, group: &Arc<super::Group>) -> Self {
        Self {
            reader,
            group: group.clone(),
        }
    }
}

impl<R: Read + PipeHandle> Read for Pipe<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        #[cfg(unix)]
        return self.group.pipes.read(&mut self.reader, buf);
        #[cfg(windows)]
        return self.group.pipes.read(self.reader.as_handle(), buf);
    }
}

impl<R: Read + PipeHandle> Pipe<R> {
    /// 分块消费输出，消费失败时终止命令，避免写端永远等待。
    pub(super) fn consume(
        mut self,
        mut sink: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut buf = vec![0; 64 << 10];
        loop {
            match self.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    if let Err(error) = sink(&buf[..n]) {
                        if error.kind() == io::ErrorKind::FileTooLarge {
                            self.group.too_large.store(true, Ordering::Relaxed);
                        }
                        self.group.kill();
                        return Err(error);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

/// 两路输出分别在后台读取，超过 `limit` 字节时终止命令。
pub(super) fn capture(
    reader: Option<impl Read + PipeHandle + Send + 'static>,
    group: &Arc<super::Group>,
    limit: usize,
) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(reader) = reader {
        let pipe = Pipe::new(reader, group);
        thread::spawn(move || {
            let mut out = Vec::new();
            let _ = pipe.consume(|data| {
                let remaining = limit - out.len();
                if data.len() > remaining {
                    out.extend_from_slice(&data[..remaining]);
                    return Err(io::ErrorKind::FileTooLarge.into());
                }
                out.extend_from_slice(data);
                Ok(())
            });
            let _ = sender.send(out);
        });
    } else {
        let _ = sender.send(Vec::new());
    }
    receiver
}
