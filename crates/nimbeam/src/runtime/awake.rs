const CHECK_NS: u64 = 60_000_000_000;

/// Keeps the computer from sleeping while it has mains power.
#[derive(Default)]
pub struct Awake {
    on: bool,
    due_ns: u64,
}

impl Awake {
    /// Follows whether the computer should stay awake. Returns when to look at the power again.
    pub fn keep(&mut self, wanted: bool, now_ns: u64) -> Option<u64> {
        if !wanted {
            self.due_ns = 0;
            self.set(false);
            return None;
        }
        if now_ns >= self.due_ns {
            self.due_ns = now_ns + CHECK_NS;
            self.on &= system::holds();
            self.set(system::plugged_in())
        }
        Some(self.due_ns)
    }

    fn set(&mut self, on: bool) {
        if self.on != on {
            self.on = on && system::hold(true);
            if !on {
                system::hold(false);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    unsafe extern "C" {
        fn nimbeam_plugged_in() -> u32;
        fn nimbeam_awake(on: u32) -> u32;
    }
    pub fn plugged_in() -> bool {
        // SAFETY: The call only reads the state of the power supply.
        unsafe { nimbeam_plugged_in() != 0 }
    }
    pub fn hold(on: bool) -> bool {
        // SAFETY: Only the main thread calls this, which owns the assertion.
        unsafe { nimbeam_awake(on.into()) != 0 }
    }
    pub fn holds() -> bool {
        true
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, GetSystemPowerStatus, SYSTEM_POWER_STATUS,
        SetThreadExecutionState,
    };
    pub fn plugged_in() -> bool {
        // SAFETY: The structure holds only numbers, for which zero is valid.
        let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        // SAFETY: The structure is valid for writing during the call.
        let known = unsafe { GetSystemPowerStatus(&mut status) } != 0;
        // A battery flag of 128 stands for a computer without one.
        known && (status.ACLineStatus == 1 || status.BatteryFlag == 128)
    }
    pub fn hold(on: bool) -> bool {
        let state = if on { ES_SYSTEM_REQUIRED } else { 0 };
        // SAFETY: The state belongs to the main thread, which lives as long as the program.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | state) != 0 }
    }
    pub fn holds() -> bool {
        true
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod system {
    use std::{fs, path::Path, sync::Mutex};
    use zbus::{Connection, Result, zvariant::OwnedFd};

    const WHY: &str = "Agents are working";
    /// The request ends when this is closed.
    static HELD: Mutex<Option<async_channel::Sender<()>>> = Mutex::new(None);

    /// Whether a mains supply is connected or the computer has no battery.
    pub fn plugged_in() -> bool {
        supplied(Path::new("/sys/class/power_supply"))
    }

    fn supplied(dir: &Path) -> bool {
        let read = |path: &Path, name| {
            let text = fs::read_to_string(path.join(name)).unwrap_or_default();
            text.trim().to_owned()
        };
        let mut battery = false;
        for supply in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = supply.path();
            // The supply of a mouse or headset does not count.
            if read(&path, "scope") == "Device" {
                continue;
            }
            if read(&path, "type") == "Battery" {
                battery = true
            } else if matches!(&*read(&path, "online"), "1" | "2") {
                return true;
            }
        }
        !battery
    }

    /// Whether the request still stands. It is given up when nothing on the computer takes it.
    pub fn holds() -> bool {
        let held = HELD.lock();
        held.is_ok_and(|held| held.as_ref().is_some_and(|keep| !keep.is_closed()))
    }

    pub fn hold(on: bool) -> bool {
        let Ok(mut held) = HELD.lock() else {
            return false;
        };
        *held = None;
        if !on {
            return true;
        }
        let (keep, ended) = async_channel::bounded::<()>(1);
        let run = move || {
            zbus::block_on(async {
                if let Ok(request) = inhibit().await {
                    let _ = ended.recv().await;
                    drop(request)
                }
            })
        };
        if std::thread::Builder::new().spawn(run).is_ok() {
            *held = Some(keep)
        }
        held.is_some()
    }

    /// Asks the desktop not to suspend by itself, or the system without such a desktop.
    async fn inhibit() -> Result<(Connection, Option<OwnedFd>)> {
        if let Ok(bus) = Connection::session().await {
            let name = "org.gnome.SessionManager";
            let suspend = 4u32;
            let body = (crate::NAME, 0u32, WHY, suspend);
            let path = "/org/gnome/SessionManager";
            let asked = bus.call_method(Some(name), path, Some(name), "Inhibit", &body);
            if asked.await.is_ok() {
                return Ok((bus, None));
            }
            let name = "org.freedesktop.PowerManagement";
            let path = "/org/freedesktop/PowerManagement/Inhibit";
            let inner = "org.freedesktop.PowerManagement.Inhibit";
            let body = (crate::NAME, WHY);
            let asked = bus.call_method(Some(name), path, Some(inner), "Inhibit", &body);
            if asked.await.is_ok() {
                return Ok((bus, None));
            }
        }
        let bus = Connection::system().await?;
        let name = "org.freedesktop.login1";
        let inner = "org.freedesktop.login1.Manager";
        let body = ("idle", crate::NAME, WHY, "block");
        let path = "/org/freedesktop/login1";
        let asked = bus.call_method(Some(name), path, Some(inner), "Inhibit", &body);
        let lock = asked.await?.body().deserialize::<OwnedFd>()?;
        Ok((bus, Some(lock)))
    }
}
