use crate::Notify;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
pub struct ConfigWatch {
    pending: Arc<AtomicBool>,
    #[cfg(unix)]
    _stop: std::os::unix::net::UnixStream,
    #[cfg(windows)]
    stop: Arc<platform::Watch>,
}
impl ConfigWatch {
    pub fn changed(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }
}
pub fn watch_config(path: &str, notify: &Notify) -> Option<ConfigWatch> {
    let pending = Arc::new(AtomicBool::new(true));
    let wake = pending.clone();
    let notify = notify.clone();
    let changed = move || {
        if !wake.swap(true, Ordering::AcqRel) {
            notify()
        }
    };
    let stop = platform::watch(std::path::Path::new(path), changed)?;
    Some(ConfigWatch {
        pending,
        #[cfg(unix)]
        _stop: stop,
        #[cfg(windows)]
        stop,
    })
}
#[cfg(target_os = "macos")]
mod platform {
    use std::{
        fs::{File, OpenOptions},
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd},
            unix::{fs::OpenOptionsExt, net::UnixStream},
        },
        path::Path,
        ptr,
    };
    fn event(fd: i32, filter: i16, fflags: u32) -> libc::kevent {
        libc::kevent {
            ident: fd as usize,
            filter,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags,
            data: 0,
            udata: ptr::null_mut(),
        }
    }
    fn register(queue: &OwnedFd, change: libc::kevent) -> Option<()> {
        // SAFETY: One initialised change is supplied and no events are requested.
        let result = unsafe {
            libc::kevent(
                queue.as_raw_fd(),
                &change,
                1,
                ptr::null_mut(),
                0,
                ptr::null(),
            )
        };
        (result == 0).then_some(())
    }
    fn observe(queue: &OwnedFd, path: &Path) -> Option<File> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_EVTONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
            .ok()?;
        register(
            queue,
            event(
                file.as_raw_fd(),
                libc::EVFILT_VNODE,
                libc::NOTE_WRITE | libc::NOTE_DELETE | libc::NOTE_RENAME,
            ),
        )?;
        Some(file)
    }
    pub fn watch(path: &Path, changed: impl Fn() + Send + 'static) -> Option<UnixStream> {
        // SAFETY: kqueue creates a descriptor without borrowing any memory.
        let fd = unsafe { libc::kqueue() };
        if fd < 0 {
            return None;
        }
        // SAFETY: The descriptor returned by kqueue is valid and uniquely owned.
        let queue = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: The owned descriptor is live and F_SETFD takes an integer flag.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return None;
        }
        let (stop, read) = UnixStream::pair().ok()?;
        register(&queue, event(read.as_raw_fd(), libc::EVFILT_READ, 0))?;
        let directory = observe(&queue, path.parent()?)?;
        let mut file = observe(&queue, path);
        let path = path.to_owned();
        std::thread::Builder::new()
            .spawn(move || {
                loop {
                    let mut out = event(0, 0, 0);
                    // SAFETY: The queue and one writable event remain live throughout the blocking wait.
                    let n = unsafe {
                        libc::kevent(queue.as_raw_fd(), ptr::null(), 0, &mut out, 1, ptr::null())
                    };
                    if n < 0
                        && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                    {
                        continue;
                    }
                    if n <= 0 || out.ident == read.as_raw_fd() as usize {
                        break;
                    }
                    if out.ident == directory.as_raw_fd() as usize
                        || file.is_none()
                        || out.fflags & (libc::NOTE_DELETE | libc::NOTE_RENAME) != 0
                    {
                        file = observe(&queue, &path)
                    }
                    changed()
                }
            })
            .ok()?;
        Some(stop)
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use std::{
        ffi::CString,
        fs::File,
        io::Read,
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::net::UnixStream,
        },
        path::Path,
    };
    pub fn watch(path: &Path, changed: impl Fn() + Send + 'static) -> Option<UnixStream> {
        let dir = CString::new(path.parent()?.as_os_str().as_encoded_bytes()).ok()?;
        // SAFETY: The call creates a descriptor with close on exec.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        // SAFETY: The new inotify descriptor has no other owner.
        let mut file = unsafe { File::from_raw_fd(fd) };
        // SAFETY: The descriptor is open and the path is NUL terminated.
        if unsafe { libc::inotify_add_watch(fd, dir.as_ptr(), 0x3ca) } < 0 {
            return None;
        }
        let (stop, read) = UnixStream::pair().ok()?;
        std::thread::Builder::new()
            .spawn(move || {
                let mut fds = [fd, read.as_raw_fd()].map(|fd| libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                });
                loop {
                    // SAFETY: Both descriptors and the array stay live until poll returns.
                    let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
                    if n < 0
                        && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                    {
                        continue;
                    }
                    if n <= 0
                        || fds[1].revents != 0
                        || !matches!(file.read(&mut [0; 4096]), Ok(1..))
                    {
                        break;
                    }
                    changed()
                }
            })
            .ok()?;
        Some(stop)
    }
}
#[cfg(windows)]
mod platform {
    use std::path::Path;
    unsafe extern "C" {
        fn nimbeam_watch(path: *const u8, len: usize) -> usize;
        fn nimbeam_wait(handle: usize) -> i32;
        fn nimbeam_stop(handle: usize);
        fn nimbeam_free(handle: usize);
    }
    use std::sync::Arc;
    pub struct Watch(usize);
    impl Drop for Watch {
        fn drop(&mut self) {
            // SAFETY: Both the waiter and the control handle have finished using the resource.
            unsafe { nimbeam_free(self.0) }
        }
    }
    pub fn watch(path: &Path, changed: impl Fn() + Send + 'static) -> Option<Arc<Watch>> {
        let dir = path.parent()?.to_str()?;
        // SAFETY: The path is borrowed only for the duration of the call.
        let handle = unsafe { nimbeam_watch(dir.as_ptr(), dir.len()) };
        if handle == 0 {
            return None;
        }
        let stop = Arc::new(Watch(handle));
        let worker = stop.clone();
        std::thread::Builder::new()
            .spawn(move || {
                // SAFETY: The worker owns a reference for the entire wait.
                while unsafe { nimbeam_wait(worker.0) } > 0 {
                    changed()
                }
            })
            .ok()?;
        Some(stop)
    }
    impl Drop for super::ConfigWatch {
        fn drop(&mut self) {
            // SAFETY: The control handle keeps the event alive while signalling the worker.
            unsafe { nimbeam_stop(self.stop.0) }
        }
    }
}
