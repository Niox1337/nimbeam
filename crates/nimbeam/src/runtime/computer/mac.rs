//! What Computer use needs from macOS. The driver runs as an application of its own, so that the
//! user gives the permissions to it and not to Nimbeam.

use super::{App, Driver, Package, Place, folder};
use nimbeam_locale::t;
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString, OsString, c_char},
    fs, io,
    os::unix::{ffi::OsStrExt, fs::DirBuilderExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};

pub const PACKAGE: Package = if cfg!(target_arch = "aarch64") {
    (
        "darwin-arm64-cli.tar.gz",
        11_692_697,
        "d4883304525f52c88004ff75c900b687dd32fea55a570285c52da6aba5d9c53e",
    )
} else {
    (
        "darwin-x86_64-cli.tar.gz",
        12_794_515,
        "887fa9c1f1866f2818e52838d18e544b82eaad59723c12532689e3dc5ceba17f",
    )
};
pub const PROGRAM: &str = "CuaDriver.app";
/// How many folders the package puts around the program.
pub const OUTER: &str = "1";
/// Whether the user has to allow the driver something in the settings of the system.
pub const ASKS: bool = true;
/// Whether the permissions the driver reports are enough.
pub const GRANTED: Option<fn(&Value) -> bool> =
    Some(|state| state["accessibility"] == true && state["screen_recording"] == true);
pub const NOT_GRANTED: &str = "macOS does not allow this yet. The user sets it up in Nimbeam under Settings, Threads, Computer use.";
pub const STOP_KEYS: &str = "ctrl-alt-cmd-.";

pub fn has_stop_keys() -> bool {
    true
}

pub fn stop_text() -> &'static str {
    t!("Control-Option-Command-Period stops it from anywhere.")
}

static APPS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

unsafe extern "C" {
    fn nimbeam_find_app(
        name: *const c_char,
        id: *mut c_char,
        label: *mut c_char,
        size: usize,
    ) -> u32;
    fn nimbeam_open_apps(add: extern "C" fn(*const c_char, *const c_char));
    fn nimbeam_app_pid(id: *const c_char) -> i32;
}

pub fn find(name: &str) -> Option<App> {
    let name = CString::new(name).ok()?;
    let (mut id, mut label) = ([0; 512], [0; 512]);
    // SAFETY: Both buffers have the given size and get a zero byte at the end.
    unsafe {
        let kind = nimbeam_find_app(name.as_ptr(), id.as_mut_ptr(), label.as_mut_ptr(), 512);
        let text = |of: &[c_char]| CStr::from_ptr(of.as_ptr()).to_string_lossy().into_owned();
        let (id, label) = (text(&id), text(&label));
        (kind > 0).then(|| App {
            open: id.clone(),
            id,
            name: label.strip_suffix(".app").unwrap_or(&label).into(),
            program: String::new(),
            browser: kind == 2,
        })
    }
}

extern "C" fn add(name: *const c_char, id: *const c_char) {
    // SAFETY: The caller passes strings that end with a zero byte and outlive the call.
    let text = |of| unsafe { CStr::from_ptr(of) }.to_string_lossy().into_owned();
    if let Ok(mut apps) = APPS.lock() {
        apps.push((text(name), text(id)))
    }
}

pub fn open_apps() -> Vec<(String, String)> {
    // SAFETY: The callback is a function that lives as long as the program.
    unsafe { nimbeam_open_apps(add) }
    APPS.lock()
        .map(|mut a| std::mem::take(&mut *a))
        .unwrap_or_default()
}

pub fn places(id: &str) -> Vec<Place> {
    let Ok(id) = CString::new(id) else {
        return vec![];
    };
    // SAFETY: The string ends with a zero byte and outlives the call.
    let pid = unsafe { nimbeam_app_pid(id.as_ptr()) };
    let place = u32::try_from(pid).ok().filter(|&pid| pid > 0);
    let place = place.map(|pid| Place {
        pid,
        window: None,
        program: String::new(),
    });
    place.into_iter().collect()
}

pub fn open(app: &App) -> bool {
    let mut cmd = Command::new("/usr/bin/open");
    cmd.args(["-g", "-b", &app.open]).stderr(Stdio::null());
    cmd.status().is_ok_and(|s| s.success())
}

/// What the driver may reach. It knows applications by their identifier here.
pub fn resources(apps: &[String], _: &[Place]) -> Value {
    let apps = apps.iter();
    let apps = apps.map(|id| json!({"bundle_id": id, "launch": false, "windows": "all"}));
    json!({"apps": apps.collect::<Vec<_>>(), "desktop": {"display": false}})
}

pub fn covers(apps: &[String], _: &[Place], id: &str, _: &Value) -> bool {
    apps.iter().any(|app| app == id)
}

/// The driver chooses from menus here.
pub fn menu(_: u64, _: &[String]) -> Option<Result<(), String>> {
    None
}

pub fn create_private(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(dir)
}

pub fn socket(dir: &Path) -> PathBuf {
    dir.join("s")
}

pub fn answers(socket: &Path) -> bool {
    UnixStream::connect(socket).is_ok()
}

pub type Life = fs::File;

pub fn server(dir: &Path, variables: &[(&str, PathBuf)]) -> Command {
    let mut cmd = Command::new("/usr/bin/open");
    cmd.args(["-n", "-g", "--stdin"]).arg(dir.join("life"));
    for (name, value) in variables {
        let mut pair = OsString::from(name);
        pair.push("=");
        pair.push(value);
        cmd.arg("--env").arg(pair);
    }
    cmd.arg(folder().join(PROGRAM)).arg("--args");
    cmd
}

/// Starts the driver, which ends with its input. One that asks for permissions does not watch it.
pub fn serve(mut cmd: Command, dir: &Path, guide: bool) -> io::Result<Life> {
    let path = dir.join("life");
    let name = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: The path ends with a zero.
    if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let life = fs::File::options().read(true).write(true).open(path)?;
    if !guide {
        cmd.args(["--embedded", "--parent-liveness-stdio"]);
    }
    let opened = cmd.status()?.success();
    opened.then_some(life).ok_or(io::ErrorKind::Other.into())
}

pub fn client(folder: &Path) -> Command {
    Command::new(folder.join(PROGRAM).join("Contents/MacOS/cua-driver"))
}

/// Ends the driver whose process this file names.
pub fn end_server(_: Option<Life>, pid: &Path) {
    let pid = fs::read_to_string(pid);
    if let Some(pid) = pid.ok().and_then(|text| text.trim().parse::<i32>().ok())
        && is_driver(pid)
    {
        // SAFETY: The process is the driver.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

fn is_driver(pid: i32) -> bool {
    let mut path = [0u8; 4096];
    // SAFETY: The buffer has the given size.
    let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    let len = usize::try_from(len).unwrap_or(0);
    path[..len].ends_with(b"/CuaDriver.app/Contents/MacOS/cua-driver")
}

pub fn lives(pid: u32) -> bool {
    // SAFETY: Signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

pub fn tar() -> Command {
    Command::new("/usr/bin/tar")
}

pub fn hide(_: &mut Command) {}

/// The driver takes its pictures together with the text here.
pub fn picture(_: &Driver, _: u64, _: u64, _: &Path) {}

pub fn unsee() {}
