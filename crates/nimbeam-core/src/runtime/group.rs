use std::{
    io,
    process::{Child, Command},
    sync::Arc,
    thread,
};

#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
#[cfg(unix)]
use std::sync::Mutex;
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::*;

#[derive(Clone)]
pub(super) struct Group {
    #[cfg(unix)]
    pid: Arc<Mutex<Option<i32>>>,
    #[cfg(windows)]
    job: Arc<OwnedHandle>,
}

impl Group {
    pub(super) fn spawn(cmd: &mut Command) -> io::Result<(Self, Child)> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let child = cmd.process_group(0).spawn()?;
            let pid = Arc::new(Mutex::new(Some(child.id() as i32)));
            Ok((Self { pid }, child))
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::{ChildExt, CommandExt};
            use windows_sys::Win32::System::Threading::{
                CREATE_NO_WINDOW, CREATE_SUSPENDED, ResumeThread,
            };
            // SAFETY: Both optional pointers are null for an unnamed job with default security.
            let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: The new job handle is owned by this group.
            let job = Arc::new(unsafe { OwnedHandle::from_raw_handle(raw) });
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: The pointer and byte count describe the live job information structure.
            if unsafe {
                SetInformationJobObject(
                    raw,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&info).cast(),
                    std::mem::size_of_val(&info) as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            let mut child = cmd
                .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
                .spawn()?;
            // SAFETY: Both handles are live during the assignment.
            let assigned = unsafe { AssignProcessToJobObject(raw, child.as_raw_handle()) } != 0;
            // SAFETY: The child owns the suspended thread until it is resumed or terminated.
            if !assigned
                || unsafe { ResumeThread(child.main_thread_handle().as_raw_handle()) } == u32::MAX
            {
                let e = io::Error::last_os_error();
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            Ok((Self { job }, child))
        }
    }

    pub(super) fn abort(&self) {
        #[cfg(unix)]
        {
            let mut id = self.pid.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pid) = id.take() {
                // SAFETY: The group leader cannot be reaped until this signal has been sent.
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                }
            }
        }
        #[cfg(windows)]
        // SAFETY: Only this command and its descendants belong to the owned job.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
        }
    }

    pub(super) fn reap(
        &self,
        child: Child,
        done: impl FnOnce(Option<i32>) + Send + 'static,
    ) -> io::Result<()> {
        let mut pending = Pending {
            group: self.clone(),
            child: Some(child),
        };
        thread::Builder::new().spawn(move || {
            let status = pending.wait();
            done(status);
        })?;
        Ok(())
    }
}

struct Pending {
    group: Group,
    child: Option<Child>,
}

impl Pending {
    fn wait(&mut self) -> Option<i32> {
        let mut child = self.child.take()?;
        #[cfg(unix)]
        {
            let mut info = std::mem::MaybeUninit::uninit();
            loop {
                // SAFETY: waitid writes siginfo and keeps the private group leader unreaped.
                let status = unsafe {
                    libc::waitid(
                        libc::P_PID,
                        child.id(),
                        info.as_mut_ptr(),
                        libc::WEXITED | libc::WNOWAIT,
                    )
                };
                if status == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    break;
                }
            }
            self.group.abort();
        }
        let status = child.wait().ok().and_then(|s| s.code());
        #[cfg(windows)]
        self.group.abort();
        status
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            self.group.abort();
            let _ = child.wait();
        }
    }
}
