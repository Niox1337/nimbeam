//! What Computer use needs from Windows. An application is known by the identifier of its package,
//! or by the path of its program.

use super::{App, Driver, Package, Place};
use nimbeam_locale::t;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::c_void,
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_PIPE_BUSY},
    System::Threading::{
        CREATE_NO_WINDOW, GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    },
};

pub const PACKAGE: Package = if cfg!(target_arch = "aarch64") {
    (
        "windows-arm64-cli.zip",
        16_852_768,
        "6f031a999c4018067c6db029703893c90412f57aab0d4530a9b5fafea7bd8a43",
    )
} else {
    (
        "windows-x86_64-cli.zip",
        17_853_681,
        "dbb712638e5512342bdb3af19245c4cf9ad84c451383a37d87df609606222708",
    )
};
pub const PROGRAM: &str = "cua-driver.exe";
/// How many folders the package puts around the program.
pub const OUTER: &str = "1";
pub const ASKS: bool = false;
pub const GRANTED: Option<fn(&Value) -> bool> = None;
pub const NOT_GRANTED: &str = "";
pub const STOP_KEYS: &str = "ctrl-alt-shift-.";
/// How long the list of the start menu counts when an application is not in it.
const FRESH: Duration = Duration::from_secs(10);
const STILL_ACTIVE: u32 = 259;

pub fn has_stop_keys() -> bool {
    true
}

pub fn stop_text() -> &'static str {
    t!("Ctrl-Alt-Shift-Period stops it from anywhere.")
}

type AddWindow = extern "C" fn(*mut c_void, u32, u64, *const u16, *const u16);
type AddInstalled = extern "C" fn(*mut c_void, *const u16, *const u16, *const u16);

unsafe extern "C" {
    fn nimbeam_windows(add: AddWindow, data: *mut c_void);
    fn nimbeam_installed(add: AddInstalled, data: *mut c_void);
    fn nimbeam_shell_name(what: *const u16, out: *mut u16, length: u32) -> i32;
    fn nimbeam_program_name(path: *const u16, out: *mut u16, length: u32) -> i32;
    fn nimbeam_is_browser(path: *const u16) -> i32;
    fn nimbeam_open_app(what: *const u16) -> i32;
    fn nimbeam_menu(window: u64, path: *const u16, out: *mut u16, length: u32) -> i32;
}

/// An application of the start menu.
#[derive(Clone)]
struct Installed {
    name: String,
    id: String,
    path: String,
}

/// # Safety
/// The text ends with a zero.
unsafe fn text(of: *const u16) -> String {
    // SAFETY: The caller passes a text that ends with a zero.
    let units = unsafe {
        let len = (0..).take_while(|&i| *of.add(i) != 0).count();
        std::slice::from_raw_parts(of, len)
    };
    String::from_utf16_lossy(units)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The name of a program without its folder and ending.
fn stem(path: &str) -> String {
    let stem = Path::new(path).file_stem().unwrap_or_default();
    stem.to_string_lossy().to_lowercase()
}

/// Each window with the application it belongs to and the path of its program.
fn windows() -> Vec<(String, String, Place)> {
    extern "C" fn add(data: *mut c_void, pid: u32, window: u64, id: *const u16, path: *const u16) {
        // SAFETY: `data` is the list below, and both texts end with a zero.
        let (list, id, path) = unsafe {
            let list = &mut *data.cast::<Vec<(String, String, Place)>>();
            (list, text(id), text(path))
        };
        let place = Place {
            pid,
            window: (window != 0).then_some(window),
            program: stem(&path),
        };
        list.push((if id.is_empty() { path.clone() } else { id }, path, place))
    }
    let mut list: Vec<(String, String, Place)> = Vec::new();
    // SAFETY: The callback only runs during the call, with the list.
    unsafe { nimbeam_windows(add, (&raw mut list).cast()) }
    list.retain(|(_, _, place)| place.pid != std::process::id());
    list
}

/// The applications of the start menu. `anew` reads them again if the known list is not fresh.
fn installed(anew: bool) -> Vec<Installed> {
    extern "C" fn add(data: *mut c_void, name: *const u16, id: *const u16, path: *const u16) {
        // SAFETY: `data` is the list below, and the texts end with a zero.
        unsafe {
            (*data.cast::<Vec<Installed>>()).push(Installed {
                name: text(name),
                id: text(id),
                path: text(path),
            })
        }
    }
    static KEPT: Mutex<Option<(Instant, Vec<Installed>)>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((read, list)) = &*kept
        && (!anew || read.elapsed() < FRESH)
    {
        return list.clone();
    }
    let mut list = Vec::new();
    // SAFETY: The callback only runs during the call, with the list.
    unsafe { nimbeam_installed(add, (&raw mut list).cast()) }
    *kept = Some((Instant::now(), list.clone()));
    list
}

/// The name of the application of a window as the user knows it.
fn name(id: &str, path: &str) -> String {
    static KEPT: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_default();
    if let Some(name) = kept.get(id) {
        return name.clone();
    }
    let mut own = [0; 256];
    let packaged = wide(&format!(r"shell:AppsFolder\{id}"));
    // SAFETY: The texts end with a zero and the buffer has the given size.
    let named = unsafe {
        id != path && nimbeam_shell_name(packaged.as_ptr(), own.as_mut_ptr(), 256) != 0
            || nimbeam_program_name(wide(path).as_ptr(), own.as_mut_ptr(), 256) != 0
    };
    let name = if named {
        // SAFETY: The text in the buffer ends with a zero.
        unsafe { text(own.as_ptr()) }
    } else {
        let name = Path::new(path).file_stem().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    kept.insert(id.into(), name.clone());
    name
}

fn app(id: String, name: String, path: &str, open: String) -> App {
    App {
        program: stem(path),
        // SAFETY: The path ends with a zero.
        browser: unsafe { nimbeam_is_browser(wide(path).as_ptr()) } != 0,
        id,
        name,
        open,
    }
}

pub fn find(wanted: &str) -> Option<App> {
    let same = |text: &str| !text.is_empty() && text.to_lowercase() == wanted.to_lowercase();
    let file = |path: &str| {
        let file = Path::new(path).file_name().unwrap_or_default();
        same(&stem(path)) || same(&file.to_string_lossy())
    };
    for (id, path, _) in windows() {
        let name = name(&id, &path);
        if same(&name) || same(&id) || file(&path) {
            let open = if id == path {
                path.clone()
            } else {
                format!(r"shell:AppsFolder\{id}")
            };
            return Some(app(id, name, &path, open));
        }
    }
    let search = |anew| {
        let list = installed(anew);
        let named = |app: &&Installed| same(&app.name) || same(&app.id);
        let found = list.iter().find(named);
        let found = found.or_else(|| list.iter().find(|app| file(&app.path)));
        found.cloned()
    };
    let mut found = search(false).or_else(|| search(true))?;
    let files = found.id == "Microsoft.Windows.Explorer";
    if files {
        found.path = "explorer.exe".into()
    }
    let packaged = files || found.id.contains('!') && found.path.is_empty();
    // What opens a page or a document is no application.
    let path = found.path.to_lowercase();
    if !packaged && (!path.ends_with(".exe") || path.ends_with("_proxy.exe")) {
        return None;
    }
    let id = if packaged { &found.id } else { &found.path };
    let open = format!(r"shell:AppsFolder\{}", found.id);
    Some(app(id.clone(), found.name.clone(), &found.path, open))
}

pub fn open_apps() -> Vec<(String, String)> {
    let mut apps = Vec::new();
    for (id, path, _) in windows() {
        if !apps.iter().any(|(_, known)| *known == id) {
            apps.push((name(&id, &path), id))
        }
    }
    apps
}

pub fn places(id: &str) -> Vec<Place> {
    let own = windows().into_iter();
    let own = own.filter(|(found, ..)| found.eq_ignore_ascii_case(id));
    let mut places: Vec<Place> = Vec::new();
    for (_, _, place) in own {
        if !places
            .iter()
            .any(|p| (p.pid, p.window) == (place.pid, place.window))
        {
            places.push(place)
        }
    }
    places
}

pub fn open(app: &App) -> bool {
    // SAFETY: The text ends with a zero.
    unsafe { nimbeam_open_app(wide(&app.open).as_ptr()) != 0 }
}

/// What the driver may reach: the processes of the applications, and single windows of the
/// process that shows those of many.
pub fn resources(_: &[String], places: &[Place]) -> Value {
    let whole = places.iter().filter(|place| place.window.is_none());
    let whole: Vec<_> = whole.map(|place| place.pid).collect();
    let single = places.iter().filter_map(|place| {
        let window = place.window?;
        Some(json!({"pid": place.pid, "window_id": window}))
    });
    let single: Vec<_> = single.collect();
    json!({"desktop": {"display": false, "applications": whole, "windows": single}})
}

pub fn covers(_: &[String], places: &[Place], _: &str, window: &Value) -> bool {
    places.iter().any(|place| place.holds(window))
}

/// Chooses from the menu bar of a window. The driver does this only for the window in front.
pub fn menu(window: u64, path: &[String]) -> Option<Result<(), String>> {
    let path: Vec<u16> = path.iter().flat_map(|name| wide(name)).chain([0]).collect();
    let mut names = [0; 2048];
    // SAFETY: Every name ends with a zero and the list with another one. The buffer has the given
    // size, and what is written there ends with a zero.
    let (answer, names) = unsafe {
        let answer = nimbeam_menu(window, path.as_ptr(), names.as_mut_ptr(), 2048);
        (answer, text(names.as_ptr()))
    };
    let why = match answer {
        0 => return Some(Ok(())),
        1 => "This window has no menu bar of the system. Look at it and click its menus.",
        2 if !names.is_empty() => {
            return Some(Err(format!(
                "There is no such menu command. There are {names}."
            )));
        }
        2 => "There is no such menu command.",
        3 => "This menu command is off now.",
        _ => "The window does not take the command.",
    };
    Some(Err(why.into()))
}

/// The folder for temporary files belongs to the user alone.
pub fn create_private(dir: &Path) -> io::Result<()> {
    fs::create_dir(dir)
}

pub fn socket(dir: &Path) -> PathBuf {
    Path::new(r"\\.\pipe").join(dir.file_name().unwrap_or_default())
}

pub fn answers(socket: &Path) -> bool {
    match fs::OpenOptions::new().read(true).write(true).open(socket) {
        Ok(_) => true,
        Err(error) => error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32),
    }
}

pub type Life = Child;

pub fn server(_: &Path, variables: &[(&str, PathBuf)]) -> Command {
    let mut cmd = client(&super::folder());
    cmd.envs(variables.iter().map(|(name, value)| (name, value)));
    cmd
}

/// Starts the driver, which ends with its input.
pub fn serve(mut cmd: Command, _: &Path, _: bool) -> io::Result<Life> {
    cmd.args(["--embedded", "--parent-liveness-stdio"]);
    cmd.stdin(Stdio::piped()).spawn()
}

pub fn client(folder: &Path) -> Command {
    let mut cmd = Command::new(folder.join(PROGRAM));
    hide(&mut cmd);
    cmd
}

pub fn end_server(life: Option<Life>, _: &Path) {
    if let Some(mut child) = life {
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub fn lives(pid: u32) -> bool {
    // SAFETY: The handle is closed after its last use.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut code = 0;
        let known = GetExitCodeProcess(process, &mut code) != 0;
        CloseHandle(process);
        !known || code == STILL_ACTIVE
    }
}

pub fn tar() -> Command {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Command::new(Path::new(&root).join(r"System32\tar.exe"))
}

/// Keeps the window of a console away.
pub fn hide(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// The driver takes its pictures together with the text here.
pub fn picture(_: &Driver, _: u64, _: u64, _: &Path) {}

pub fn unsee() {}
