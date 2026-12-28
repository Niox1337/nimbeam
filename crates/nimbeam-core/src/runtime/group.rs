use std::{
    io,
    process::{Child, Command},
    sync::Arc,
    thread,
};

#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
#[cfg(unix)]
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::*;

#[derive(Clone)]
pub(crate) struct Group {
    #[cfg(unix)]
    pid: Arc<Mutex<Option<i32>>>,
    #[cfg(windows)]
    job: Arc<OwnedHandle>,
}

impl Group {
    pub(crate) fn spawn(cmd: &mut Command) -> io::Result<(Self, Child)> {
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

    pub(crate) fn abort(&self) {
        #[cfg(unix)]
        {
            let mut id = self.pid.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pid) = id.take() {
                end_tree(pid)
            }
        }
        #[cfg(windows)]
        // SAFETY: Only this command and its descendants belong to the owned job.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
        }
    }

    pub(crate) fn reap(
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

/// Ends a group with everything its leader has started, also in groups of its own.
/// The caller keeps the leader from being reaped.
#[cfg(unix)]
fn end_tree(leader: i32) {
    let mut found = vec![leader];
    let mut i = 0;
    while let Some(&pid) = found.get(i) {
        // SAFETY: A stopped parent does not reap the processes found here.
        unsafe { libc::kill(pid, libc::SIGSTOP) };
        found.extend(children(pid));
        i += 1
    }
    let end = |pid| {
        // SAFETY: The call only sends a signal.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    };
    found.iter().for_each(|&pid| end(pid));
    // A process that was starting another one still finishes that, and the new one is in its group.
    let until = Instant::now() + Duration::from_millis(200);
    for pid in found {
        while !ended(pid) && Instant::now() < until {
            thread::sleep(Duration::from_micros(100))
        }
        end(-pid)
    }
}

#[cfg(target_os = "macos")]
fn ended(pid: i32) -> bool {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = std::mem::size_of_val(&info) as i32;
    // SAFETY: The pointer and the size describe the structure, which is read only when filled.
    unsafe {
        let at = info.as_mut_ptr().cast();
        libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, at, size) != size
            || info.assume_init().pbi_status == libc::SZOMB
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn ended(pid: i32) -> bool {
    status(pid).is_none_or(|(state, _)| matches!(&*state, "Z" | "X"))
}

/// The state and the parent of a process.
#[cfg(all(unix, not(target_os = "macos")))]
fn status(pid: i32) -> Option<(String, i32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // They follow the name in brackets.
    let (_, rest) = stat.rsplit_once(')')?;
    let mut parts = rest.split_whitespace();
    Some((parts.next()?.into(), parts.next()?.parse().ok()?))
}

#[cfg(target_os = "macos")]
fn children(pid: i32) -> Vec<i32> {
    let mut all = vec![0; 256];
    loop {
        let size = std::mem::size_of_val(&all[..]) as i32;
        // SAFETY: The pointer and the size describe the vector.
        let count = unsafe { libc::proc_listchildpids(pid, all.as_mut_ptr().cast(), size) };
        let count = count.max(0) as usize;
        if count < all.len() {
            all.truncate(count);
            // Zero and negative numbers name groups in `kill`.
            all.retain(|&pid| pid > 1);
            return all;
        }
        all.resize(all.len() * 2, 0)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn children(pid: i32) -> Vec<i32> {
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    let ids = all.filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    ids.filter(|&id| status(id).is_some_and(|(_, parent)| parent == pid))
        .collect()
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read},
        process::Stdio,
    };

    #[test]
    fn a_command_in_a_group_of_its_own_ends_with_its_agent() {
        // With job control, each command in the background gets a group of its own.
        let script = "set -m; sh -c 'echo up; sleep 300' & wait";
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]).stdout(Stdio::piped());
        let (group, mut child) = Group::spawn(&mut cmd).unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        out.read_line(&mut String::new()).unwrap();
        group.reap(child, |_| ()).unwrap();
        group.abort();
        // The output ends once no process holds it any more.
        let (send, ended) = std::sync::mpsc::channel();
        thread::spawn(move || send.send(out.read_to_end(&mut Vec::new()).is_ok()));
        assert_eq!(ended.recv_timeout(Duration::from_secs(10)), Ok(true));
    }
}
