//! What Computer use needs from Linux. An application is known by the name of its desktop file, or
//! by the path of its program.

use super::{App, Driver, Package, Place};
use nimbeam_locale::t;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    env, fs, io,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        net::UnixStream,
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

pub const PACKAGE: Package = if cfg!(target_arch = "aarch64") {
    (
        "linux-arm64-cli.tar.gz",
        14_046_924,
        "ce1697df122337e3e30a037f575ba750907378b02d1b75e1f0a0cb8c0e8d9452",
    )
} else {
    (
        "linux-x86_64-cli.tar.gz",
        14_836_183,
        "d8f641a64a6dd994ff082c91c992f7a00a8517d1ef0d34e5d2ffe0378c71c81e",
    )
};
pub const PROGRAM: &str = "cua-driver";
/// How many folders the package puts around the program.
pub const OUTER: &str = "0";
pub const ASKS: bool = false;
/// Whether the permissions the driver reports are enough.
pub const GRANTED: Option<fn(&Value) -> bool> =
    Some(|state| state["atspi"] == true && (state["x11"] == true || state["wayland"] == true));
pub const NOT_GRANTED: &str =
    "This desktop shows no windows to other programs. Its accessibility service (AT-SPI) is off.";
pub const STOP_KEYS: &str = "ctrl-alt-shift-.";
/// Programs that run others, whose first argument names the application.
const RUNNERS: [&str; 6] = ["python", "perl", "ruby", "gjs", "node", "electron"];

/// Wayland leaves the keys of other applications to the desktop.
pub fn has_stop_keys() -> bool {
    env::var_os("WAYLAND_DISPLAY").is_none()
}

pub fn stop_text() -> &'static str {
    t!("Ctrl-Alt-Shift-Period stops it from anywhere.")
}

/// A desktop file.
#[derive(Default)]
struct Entry {
    id: String,
    /// Its name, in the language of the user first.
    names: Vec<String>,
    program: String,
    exec: Vec<String>,
    file: PathBuf,
    browser: bool,
    /// Left out of menus, or run in a terminal.
    hidden: bool,
}

/// A process of the user.
struct Process {
    pid: u32,
    path: String,
    program: String,
    /// The desktop file it was started from, and whether its parent was instead.
    file: Option<(PathBuf, bool)>,
    /// The end of the name of its control group, which holds the name of a desktop file.
    group: String,
}

fn stem(path: &str) -> String {
    let path = path.strip_suffix("/app.asar").unwrap_or(path);
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.strip_suffix(".py").unwrap_or(name);
    name.to_lowercase()
}

/// Splits the command of a desktop file. The places for files are left out.
fn split(exec: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted, mut begun) = (vec![], String::new(), false, false);
    let mut rest = exec.chars();
    while let Some(c) = rest.next() {
        match c {
            '"' => {
                quoted = !quoted;
                begun = true
            }
            '\\' => word.extend(rest.next()),
            '%' => match rest.next() {
                Some('%') => word.push('%'),
                _ => continue,
            },
            ' ' | '\t' if !quoted => {
                if begun || !word.is_empty() {
                    words.push(std::mem::take(&mut word))
                }
                begun = false
            }
            c => word.push(c),
        }
    }
    if begun || !word.is_empty() {
        words.push(word)
    }
    words
}

/// The program that a command ends up running.
fn program(exec: &[String]) -> String {
    let mut words = exec.iter().map(String::as_str);
    let mut first = words.next().unwrap_or_default();
    if stem(first) == "env" {
        first = words.find(|w| !w.contains('=')).unwrap_or_default()
    }
    if stem(first) == "flatpak" {
        let named = exec.iter().find_map(|w| w.strip_prefix("--command="));
        return named.map(stem).unwrap_or_default();
    }
    script(first, words).map_or_else(|| stem(first), stem)
}

/// The script that a program runs.
fn script<'a>(path: &str, mut arguments: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let name = stem(path);
    let runs = RUNNERS.iter().any(|runner| name.starts_with(runner));
    arguments.find(|a| runs && !a.starts_with('-'))
}

fn read_entry(file: PathBuf, id: String, language: &str) -> Option<Entry> {
    let text = fs::read_to_string(&file).ok()?;
    let mut entry = Entry {
        id,
        file,
        ..Entry::default()
    };
    let inside = text.lines().skip_while(|l| l.trim() != "[Desktop Entry]");
    for line in inside.skip(1).take_while(|line| !line.starts_with('[')) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Name" => entry.names.push(value.into()),
            "Exec" => entry.exec = split(value),
            "Type" if value != "Application" => return None,
            "Hidden" if value == "true" => return None,
            "NoDisplay" | "Terminal" => entry.hidden |= value == "true",
            "MimeType" => entry.browser = value.split(';').any(|m| m == "x-scheme-handler/http"),
            key => {
                let own = key.strip_prefix("Name[").and_then(|k| k.strip_suffix(']'));
                if own.is_some_and(|l| language == l || language.split('_').next() == Some(l)) {
                    entry.names.insert(0, value.into())
                }
            }
        }
    }
    entry.program = program(&entry.exec);
    (!entry.names.is_empty() && !entry.exec.is_empty()).then_some(entry)
}

/// The desktop files, those of the user before those of the system.
fn entries() -> Vec<Entry> {
    fn walk(
        root: &Path,
        prefix: &str,
        seen: &mut HashSet<String>,
        add: &mut dyn FnMut(PathBuf, String),
    ) {
        for file in fs::read_dir(root).into_iter().flatten().flatten() {
            let (path, name) = (file.path(), file.file_name());
            let name = name.to_string_lossy();
            if let Some(id) = name.strip_suffix(".desktop") {
                let id = format!("{prefix}{id}");
                if seen.insert(id.clone()) {
                    add(path, id)
                }
            } else if prefix.is_empty() && file.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&path, &format!("{name}-"), seen, add)
            }
        }
    }
    let set = |name: &str| env::var(name).ok().filter(|value| !value.is_empty());
    let language = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set);
    let language = language.unwrap_or_default();
    let language = language.split(['.', '@']).next().unwrap_or_default();
    let own = set("XDG_DATA_HOME").or_else(|| Some(format!("{}/.local/share", set("HOME")?)));
    let system = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let (mut seen, mut entries) = (HashSet::new(), Vec::new());
    for root in own.iter().map(String::as_str).chain(system.split(':')) {
        let root = Path::new(root).join("applications");
        walk(&root, "", &mut seen, &mut |file, id| {
            entries.extend(read_entry(file, id, language))
        })
    }
    entries
}

fn processes() -> Vec<Process> {
    // SAFETY: The call cannot fail.
    let user = unsafe { libc::getuid() };
    let own = std::process::id();
    let numbers = fs::read_dir("/proc").into_iter().flatten().flatten();
    let read = numbers.filter_map(|dir| {
        let pid = dir.file_name().to_str()?.parse().ok()?;
        if pid == own || dir.metadata().ok()?.uid() != user {
            return None;
        }
        let at = dir.path();
        let line = fs::read(at.join("cmdline")).ok()?;
        let line = String::from_utf8_lossy(&line);
        let mut words = line.split('\0').filter(|word| !word.is_empty());
        let first = words.next()?;
        let path = fs::read_link(at.join("exe"));
        let path = path.map_or_else(|_| first.into(), |p| p.to_string_lossy().into_owned());
        let mut path = path.strip_suffix(" (deleted)").unwrap_or(&path).to_owned();
        if let Some(script) = script(&path, words) {
            let from = fs::read_link(at.join("cwd")).unwrap_or_default();
            path = from.join(script).to_string_lossy().into_owned()
        }
        let group = fs::read_to_string(at.join("cgroup")).unwrap_or_default();
        let group = group.trim_end().rsplit('/').next().unwrap_or_default();
        // The name of the program stands in parentheses and may hold any character.
        let stat = fs::read_to_string(at.join("stat")).ok()?;
        let parent: u32 = stat.rsplit_once(") ")?.1.split(' ').nth(1)?.parse().ok()?;
        let (mut file, mut started) = (None, None);
        for pair in fs::read(at.join("environ"))
            .unwrap_or_default()
            .split(|&b| b == 0)
        {
            let pair = String::from_utf8_lossy(pair);
            if let Some(value) = pair.strip_prefix("GIO_LAUNCHED_DESKTOP_FILE=") {
                file = Some(PathBuf::from(value))
            } else if let Some(value) = pair.strip_prefix("GIO_LAUNCHED_DESKTOP_FILE_PID=") {
                started = value.parse::<u32>().ok()
            }
        }
        Some(Process {
            pid,
            program: stem(&path),
            path,
            file: file
                .filter(|_| started.is_some_and(|s| s == pid || s == parent))
                .map(|file| (file, started != Some(pid))),
            group: group.replace("\\x2d", "-"),
        })
    });
    read.collect()
}

/// The desktop file of a process.
fn entry_of<'a>(process: &Process, entries: &'a [Entry]) -> Option<&'a Entry> {
    let started = |by_parent| {
        let (file, parent) = process.file.as_ref()?;
        let own = |e: &&Entry| e.file == *file && *parent == by_parent;
        entries.iter().find(own)
    };
    let named = |hidden| {
        let own = |e: &&Entry| e.hidden == hidden && e.program == process.program;
        entries.iter().find(own)
    };
    let grouped = || entries.iter().find(|e| in_group(&process.group, &e.id));
    started(false)
        .or_else(|| named(false))
        .or_else(|| started(true))
        .or_else(grouped)
        .or_else(|| named(true))
}

/// Whether a control group such as `app-gnome-org.gnome.Maps-1234.scope` is that of a desktop file.
fn in_group(group: &str, id: &str) -> bool {
    let Some(name) = group.strip_prefix("app-") else {
        return false;
    };
    let name = name.rsplit_once('.').map_or(name, |(name, _)| name);
    let name = name.rsplit_once(['-', '@']).map_or(name, |(name, _)| name);
    let launcher = name.strip_suffix(id);
    launcher.is_some_and(|l| l.is_empty() || l.ends_with('-') && !l[..l.len() - 1].contains('-'))
}

fn app_of(entry: &Entry) -> App {
    App {
        id: entry.id.clone(),
        name: entry.names[0].clone(),
        program: entry.program.clone(),
        browser: entry.browser,
        open: entry.file.to_string_lossy().into_owned(),
    }
}

pub fn find(wanted: &str) -> Option<App> {
    let same = |text: &str| !text.is_empty() && text.to_lowercase() == wanted.to_lowercase();
    let entries = entries();
    let named = |e: &&Entry| e.names.iter().any(|name| same(name)) || same(&e.id);
    let short = |e: &&Entry| same(&e.program) || e.id.rsplit('.').next().is_some_and(same);
    let shown = || entries.iter().filter(|e| !e.hidden);
    let found = shown().find(named).or_else(|| shown().find(short));
    if let Some(entry) = found.or_else(|| entries.iter().find(named)) {
        return Some(app_of(entry));
    }
    let process = processes().into_iter();
    let process = { process }.find(|p| same(&p.program) || p.path == wanted)?;
    if let Some(entry) = entry_of(&process, &entries) {
        return Some(app_of(entry));
    }
    Some(App {
        id: process.path.clone(),
        name: process.program.clone(),
        program: process.program,
        browser: false,
        open: String::new(),
    })
}

pub fn open_apps() -> Vec<(String, String)> {
    let entries = entries();
    let mut apps: Vec<(String, String)> = Vec::new();
    for process in processes() {
        if let Some(entry) = entry_of(&process, &entries).filter(|e| !e.hidden)
            && !apps.iter().any(|(_, id)| *id == entry.id)
        {
            apps.push((entry.names[0].clone(), entry.id.clone()))
        }
    }
    apps
}

pub fn places(id: &str) -> Vec<Place> {
    let entries = entries();
    let own = processes().into_iter().filter(|process| {
        let entry = entry_of(process, &entries);
        entry.map_or(process.path.as_str(), |entry| &entry.id) == id
    });
    let own = own.map(|process| Place {
        pid: process.pid,
        window: None,
        program: process.program,
    });
    own.collect()
}

/// Starts an application on its own, with the marks by which its process is found again.
pub fn open(app: &App) -> bool {
    let entry = entries().into_iter().find(|entry| entry.id == app.id);
    let Some(entry) = entry.filter(|entry| Path::new(&app.open) == entry.file) else {
        return false;
    };
    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        r#"(export GIO_LAUNCHED_DESKTOP_FILE_PID=$(exec sh -c 'echo $PPID'); exec "$@") &"#,
        "sh",
    ]);
    cmd.args(entry.exec)
        .env("GIO_LAUNCHED_DESKTOP_FILE", entry.file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    cmd.status().is_ok_and(|status| status.success())
}

/// What the driver may reach: the processes of the applications.
pub fn resources(_: &[String], places: &[Place]) -> Value {
    let pids: Vec<_> = places.iter().map(|place| place.pid).collect();
    json!({"desktop": {"display": false, "applications": pids}})
}

pub fn covers(_: &[String], places: &[Place], _: &str, window: &Value) -> bool {
    places.iter().any(|place| place.holds(window))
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

pub type Life = Child;

pub fn server(_: &Path, variables: &[(&str, PathBuf)]) -> Command {
    let mut cmd = client(&super::folder());
    // The keys of the X server lie in the folder of the user, which the driver does not see.
    if env::var_os("XAUTHORITY").is_none()
        && let Some(home) = env::var_os("HOME")
    {
        cmd.env("XAUTHORITY", Path::new(&home).join(".Xauthority"));
    }
    cmd.envs(variables.iter().map(|(name, value)| (name, value)));
    cmd
}

/// Starts the driver, which ends with its input.
pub fn serve(mut cmd: Command, _: &Path, _: bool) -> io::Result<Life> {
    cmd.args(["--embedded", "--parent-liveness-stdio"]);
    cmd.stdin(Stdio::piped()).spawn()
}

pub fn client(folder: &Path) -> Command {
    Command::new(folder.join(PROGRAM))
}

/// The desktop file by which KWin lets the driver see windows.
fn grant() -> Option<PathBuf> {
    let set = |name| env::var_os(name).filter(|value| !value.is_empty());
    let data = set("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.or_else(|| Some(Path::new(&set("HOME")?).join(".local/share")))?;
    Some(data.join("applications/dev.nimbeam.computer.desktop"))
}

/// Lets KWin show windows to the driver.
fn let_see() -> Option<()> {
    let driver = super::folder().join(PROGRAM);
    let driver = driver.to_str()?;
    if driver.contains(['"', '\\', '$', '`', '%', '\n']) {
        return None;
    }
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Nimbeam Computer Use\nExec=\"{driver}\" serve\n\
         NoDisplay=true\nX-KDE-Wayland-Interfaces=org_kde_plasma_window_management\n\
         X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n"
    );
    let file = grant()?;
    if fs::read_to_string(&file).ok().as_deref() != Some(&text) {
        fs::create_dir_all(file.parent()?).ok()?;
        fs::write(&file, text).ok()?;
        quiet(&mut Command::new("kbuildsycoca6"))
    }
    Some(())
}

fn quiet(cmd: &mut Command) {
    let cmd = cmd.stdin(Stdio::null()).stdout(Stdio::null());
    let _ = cmd.stderr(Stdio::null()).status();
}

/// Whether KWin names a window `caption` whose text calls it `name`. KWin adds the application.
fn captions(caption: &str, name: &str) -> bool {
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (caption, name) = (words(caption), words(name));
    let short = caption.rsplit_once(" \u{2014} ").map(|(short, _)| short);
    caption == name || short == Some(&name)
}

/// Takes the picture of a window on KDE, where the driver needs a switch for it. While that is on,
/// it knows windows by other numbers and finds the text of fewer, so it goes off again at once.
pub fn picture(driver: &Driver, pid: u64, window: u64, path: &Path) {
    let kde = env::var("XDG_CURRENT_DESKTOP").is_ok_and(|names| {
        let mut names = names.split(':');
        names.any(|name| name.eq_ignore_ascii_case("kde"))
    });
    if !kde || env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    let windows = || {
        let found = driver.call("list_windows", &json!({"pid": pid}), None);
        let windows = found.ok()?["windows"].as_array()?.clone();
        Some(windows)
    };
    let take = || {
        let known = windows()?;
        let_see()?;
        // This also waits until KWin answers. The desktop file of the driver goes to its folder.
        let mut switch = client(&super::folder());
        switch.args(["kwin-capture", "on"]).envs(driver.variables());
        quiet(switch.env("XDG_DATA_HOME", driver.dir.join("data")));
        let shown = windows()?;
        let found = match &shown[..] {
            [one] => one,
            _ => {
                let own = known.iter().find(|w| w["window_id"] == window)?;
                let name = own["title"].as_str()?;
                let same = |w: &&Value| w["title"].as_str().is_some_and(|t| captions(t, name));
                let mut same = shown.iter().filter(same);
                same.next().filter(|_| same.next().is_none())?
            }
        };
        let arguments = json!({
            "pid": pid, "window_id": found["window_id"], "session": "picture",
            "include_accessibility_tree": false, "screenshot_format": "jpeg"
        });
        driver.call("get_window_state", &arguments, Some(path)).ok()
    };
    take();
    let _ = fs::remove_file(driver.dir.join(".cua-driver/kwin-window-capture"));
}

/// Takes back what `picture` leaves behind.
pub fn unsee() {
    if let Some(file) = grant() {
        let _ = fs::remove_file(file);
    }
}

pub fn end_server(life: Option<Life>, _: &Path) {
    if let Some(mut child) = life {
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub fn lives(pid: u32) -> bool {
    // SAFETY: Signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

pub fn tar() -> Command {
    Command::new("tar")
}

pub fn hide(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_names_the_application_it_runs() {
        for (exec, name) in [
            ("firefox %u", "firefox"),
            ("env GTK_A=1 /usr/bin/gedit %U", "gedit"),
            ("/usr/bin/python3 -Es /usr/bin/terminator", "terminator"),
            ("\"/opt/My App/app\" --open", "app"),
            (
                "/usr/bin/flatpak run --command=kgx org.x.Y @@u %U @@",
                "kgx",
            ),
        ] {
            assert_eq!(program(&split(exec)), name)
        }
        assert!(in_group(
            "app-gnome-org.gnome.Maps-12.scope",
            "org.gnome.Maps"
        ));
        assert!(in_group("app-google-chrome@1.service", "google-chrome"));
        assert!(!in_group("app-flatpak-org.x.Y-12.scope", "Y"));
    }
}
