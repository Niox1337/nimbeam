//! Cua Driver, with which agents operate the applications of this computer. It only runs while an
//! agent uses it, and only reaches the applications the user has allowed.

use super::{Notify, Worker};
use crate::{ComputerSetup, ComputerWork, Section, State};
use nimbeam_core::{
    Act, Ask, Deed, Reach, SCREEN, Seat, ServiceCall, Spot, data_dir, reach, use_proxy,
};
use nimbeam_locale::{mark, t, tr};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read, Write},
    os::unix::{fs::DirBuilderExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

const VERSION: &str = "0.88.2";
const SOURCE: &str = "https://github.com/trycua/cua/releases/download/cua-driver-rs-v0.88.2/cua-driver-rs-0.88.2-darwin-universal.tar.gz";
const BYTES: u64 = 59_573_835;
const SHA256: &str = "65a1c85a7399368c820e4e02510d7434d82521a7108ac2ed00ac68a770f0ceac";
const FOLDER: &str = "nimbeam-computer-";
/// How much of a window an answer shows.
const SHOWN: usize = 24 << 10;
/// How long an application or the driver may take to start.
const START: Duration = Duration::from_secs(10);
/// How long the user has for the permissions of the system.
const GRANT: Duration = Duration::from_secs(600);

mod system {
    use super::App;
    use std::{
        ffi::{CStr, CString, c_char},
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    static APPS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    static PRESSED: AtomicBool = AtomicBool::new(false);
    static NOTIFY: Mutex<Option<super::Notify>> = Mutex::new(None);

    unsafe extern "C" {
        fn nimbeam_find_app(
            name: *const c_char,
            id: *mut c_char,
            label: *mut c_char,
            size: usize,
        ) -> u32;
        fn nimbeam_open_apps(add: extern "C" fn(*const c_char, *const c_char));
        fn nimbeam_app_pid(id: *const c_char) -> i32;
        fn nimbeam_stop_key(report: Option<extern "C" fn()>);
    }

    pub fn find(name: &str) -> Option<App> {
        let name = CString::new(name).ok()?;
        let (mut id, mut label) = ([0; 512], [0; 512]);
        // SAFETY: Both buffers have the given size and get a zero byte at the end.
        unsafe {
            let kind = nimbeam_find_app(name.as_ptr(), id.as_mut_ptr(), label.as_mut_ptr(), 512);
            let text = |of: &[c_char]| CStr::from_ptr(of.as_ptr()).to_string_lossy().into_owned();
            let label = text(&label);
            (kind > 0).then(|| App {
                id: text(&id),
                name: label.strip_suffix(".app").unwrap_or(&label).into(),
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

    pub fn pid(id: &str) -> Option<i32> {
        let id = CString::new(id).ok()?;
        // SAFETY: The string ends with a zero byte and outlives the call.
        Some(unsafe { nimbeam_app_pid(id.as_ptr()) }).filter(|&pid| pid > 0)
    }

    extern "C" fn press() {
        PRESSED.store(true, Ordering::Relaxed);
        if let Ok(notify) = NOTIFY.lock()
            && let Some(notify) = &*notify
        {
            notify()
        }
    }

    /// Listens for the keys that stop an agent, or no longer.
    pub fn stop_key(notify: Option<super::Notify>) {
        let on = notify.is_some();
        if let Ok(mut kept) = NOTIFY.lock() {
            *kept = notify
        }
        PRESSED.store(false, Ordering::Relaxed);
        // SAFETY: The callback is a function that lives as long as the program.
        unsafe { nimbeam_stop_key(on.then_some(press as extern "C" fn())) }
    }

    pub fn stop_pressed() -> bool {
        PRESSED.swap(false, Ordering::Relaxed)
    }
}

struct App {
    id: String,
    name: String,
    browser: bool,
}

fn bundle() -> PathBuf {
    let dir = Path::new(&data_dir()).join("computer");
    dir.join(VERSION).join("CuaDriver.app")
}

/// A run of the driver, with its socket and rules in a folder only the user can open.
#[derive(Clone)]
struct Driver(PathBuf);

impl Driver {
    fn new() -> Self {
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let name = format!("{FOLDER}{}-{run}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    /// Starts it for these applications. `guide` lets it first ask for the permissions it lacks.
    fn start(&self, apps: &[String], guide: bool) -> Result<(), String> {
        let failed = |_| mark!("The driver could not be started.").to_owned();
        self.stop();
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&self.0)
            .map_err(failed)?;
        let apps: Vec<_> = apps
            .iter()
            .map(|id| json!({"bundle_id":id,"launch":false,"windows":"all"}))
            .collect();
        let tools = json!([
            "check_permissions",
            "list_windows",
            "get_window_state",
            "click",
            "type_text",
            "press_key",
            "scroll",
            "invoke_menu"
        ]);
        let background = |tool| {
            json!({"tool":tool,"constraints":{
                "delivery_mode":{"optional":true,"allowed":["background"]}
            }})
        };
        let rules = ["click", "type_text", "press_key", "scroll", "invoke_menu"].map(background);
        let bounds = json!({
            "version": 3,
            "expires_after": "8h",
            "idle_timeout": "10m",
            "allow": {"tools": tools},
            "resources": {"apps": apps, "desktop": {"display": false}}
        });
        let policy = json!({"allow": {
            "tools": ["check_permissions", "list_windows", "get_window_state"],
            "rules": rules
        }});
        fs::write(self.0.join("bounds.json"), bounds.to_string()).map_err(failed)?;
        fs::write(self.0.join("policy.json"), policy.to_string()).map_err(failed)?;
        let mut cmd = Command::new("/usr/bin/open");
        cmd.args(["-n", "-g"]);
        for (name, value) in self.variables() {
            let mut pair = std::ffi::OsString::from(name);
            pair.push("=");
            pair.push(value);
            cmd.arg("--env").arg(pair);
        }
        cmd.arg(bundle()).args(["--args", "serve", "--socket"]);
        cmd.arg(self.socket())
            .arg("--pid-file")
            .arg(self.0.join("pid"));
        cmd.args(["--permission-mode", "bounded", "--capability-manifest"]);
        cmd.arg(self.0.join("bounds.json"));
        cmd.args([
            "--approve-capability-manifest",
            "--no-automation-prompts",
            "--no-overlay",
        ]);
        if !guide {
            cmd.arg("--no-permissions-gate");
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if !cmd.status().map_err(failed)?.success() {
            return Err(mark!("The driver could not be started.").into());
        }
        let started = Instant::now();
        while !guide && !self.up() {
            if started.elapsed() > START {
                return Err(mark!("The driver did not start.").into());
            }
            thread::sleep(Duration::from_millis(20))
        }
        Ok(())
    }

    fn variables(&self) -> [(&'static str, PathBuf); 5] {
        [
            ("HOME", self.0.clone()),
            ("CUA_DRIVER_RS_HOME", self.0.join("home")),
            ("CUA_DRIVER_RS_TELEMETRY_ENABLED", "0".into()),
            ("CUA_TELEMETRY_ENABLED", "0".into()),
            ("CUA_DRIVER_POLICY_FILE", self.0.join("policy.json")),
        ]
    }

    fn socket(&self) -> PathBuf {
        self.0.join("s")
    }

    fn up(&self) -> bool {
        UnixStream::connect(self.socket()).is_ok()
    }

    /// Calls one of its tools. The arguments go through standard input, where other programs do not
    /// see them.
    fn call(&self, tool: &str, arguments: &Value, picture: Option<&Path>) -> Result<Value, String> {
        let failed = |_| mark!("The driver does not answer.").to_owned();
        let mut cmd = Command::new(bundle().join("Contents/MacOS/cua-driver"));
        cmd.args(["call", tool, "--socket"]).arg(self.socket());
        if let Some(path) = picture {
            cmd.arg("--screenshot-out-file").arg(path);
        }
        let mut child = cmd
            .envs(self.variables())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(arguments.to_string().as_bytes());
        }
        let out = child.wait_with_output().map_err(failed)?;
        let answer = serde_json::from_slice::<Value>(&out.stdout).unwrap_or_default();
        if out.status.success() {
            return Ok(answer);
        }
        let why = answer["refusal"]["message"].as_str().map(str::to_owned);
        let why = why.unwrap_or_else(|| String::from_utf8_lossy(&out.stderr).trim().into());
        Err(if why.is_empty() {
            mark!("This did not work.").into()
        } else {
            why
        })
    }

    fn granted(&self) -> Result<bool, String> {
        let state = self.call("check_permissions", &json!({}), None)?;
        Ok(state["accessibility"] == true && state["screen_recording"] == true)
    }

    /// Ends it in the middle of whatever it does.
    fn kill(&self) {
        let pid = fs::read_to_string(self.0.join("pid"));
        if let Some(pid) = pid.ok().and_then(|text| text.trim().parse::<i32>().ok())
            && is_driver(pid)
        {
            // SAFETY: The process is the driver.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }

    fn stop(&self) {
        self.kill();
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn is_driver(pid: i32) -> bool {
    let mut path = [0u8; 4096];
    // SAFETY: The buffer has the given size.
    let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    let len = usize::try_from(len).unwrap_or(0);
    path[..len].ends_with(b"/CuaDriver.app/Contents/MacOS/cua-driver")
}

/// Ends the drivers of a Nimbeam that no longer runs.
fn clear() {
    for entry in fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name();
        let owner = name
            .to_str()
            .and_then(|n| n.strip_prefix(FOLDER)?.split_once('-'));
        // SAFETY: Signal 0 only asks whether the process exists.
        let lives = |pid| unsafe { libc::kill(pid, 0) == 0 };
        if owner.is_some_and(|(pid, _)| pid.parse().is_ok_and(|pid| !lives(pid))) {
            Driver(entry.path()).stop()
        }
    }
}

struct Job {
    act: Act,
    app: App,
    allowed: Vec<String>,
    call: ServiceCall,
}

/// The agent that operates the computer now. Only one does at a time.
struct Session {
    seat: Seat,
    stopped: Arc<AtomicBool>,
    driver: Driver,
    jobs: Sender<Job>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.driver.stop();
        system::stop_key(None)
    }
}

/// The hands of the agents, with the applications the user has allowed in each thread.
#[derive(Default)]
pub struct Computer {
    session: Option<Session>,
    allowed: Vec<(u64, String)>,
}

fn find(act: &Act) -> Result<(App, Reach), String> {
    let app = system::find(&act.app)
        .ok_or_else(|| format!("There is no app {}. do apps lists the open ones.", act.app))?;
    let reach = reach(&app.id, app.browser);
    let why = match reach {
        Reach::Nothing => "is closed to agents",
        _ if reach >= act.deed.needs() => return Ok((app, reach)),
        Reach::See => "can only be looked at and scrolled",
        _ => "takes clicks, but no keys, text or menus",
    };
    Err(format!("{} {why}. The user has to do this.", app.name))
}

impl Computer {
    /// Ends the driver with the turn of its agent, and at once when the user presses the stop keys.
    pub fn tick(&mut self, s: &mut State) {
        let Some(session) = &self.session else {
            return;
        };
        let pressed = system::stop_pressed();
        if pressed {
            s.stage.stops.push(session.seat.thread)
        }
        if pressed || !s.settings.prefs.computer || !s.stage.live.contains(&session.seat) {
            self.session = None
        }
    }

    /// What the user has to allow before an action, if anything.
    pub fn approval(&self, seat: Seat, act: &Act) -> Result<Option<Ask>, String> {
        if act.deed == Deed::Apps {
            return Ok(None);
        }
        if self.session.as_ref().is_some_and(|s| s.seat != seat) {
            return Err("Another thread operates the computer. Try again later.".into());
        }
        let (app, reach) = find(act)?;
        if self
            .allowed
            .iter()
            .any(|(t, id)| *t == seat.thread && *id == app.id)
        {
            return Ok(None);
        }
        let agent = seat.agent.label();
        let mut detail = match reach {
            Reach::Full => t!(
                "{agent} can see and operate it in this thread until Nimbeam quits.",
                agent
            ),
            Reach::Click => t!(
                "{agent} can see it and click, but not type in this thread until Nimbeam quits.",
                agent
            ),
            _ => t!(
                "{agent} can see it, but not click or type in this thread until Nimbeam quits.",
                agent
            ),
        };
        let risk = match app.id.as_str() {
            "com.apple.finder" => t!("Finder can move and delete files."),
            "com.apple.systempreferences" => t!("Its switches decide how this Mac is protected."),
            _ => "",
        };
        let stop = t!("Control-Option-Command-Period stops it from anywhere.");
        for line in [risk, stop, &app.id] {
            if !line.is_empty() {
                detail.push('\n');
                detail.push_str(line)
            }
        }
        Ok(Some(Ask {
            tool: t!("Use {name}", name = app.name),
            detail,
            lasting: true,
            ..Ask::default()
        }))
    }

    /// Does what `approval` has let through.
    pub fn run(&mut self, seat: Seat, act: Act, call: ServiceCall, notify: &Notify) {
        if act.deed == Deed::Apps {
            let apps = system::open_apps().into_iter();
            let apps: Vec<_> = apps.map(|(name, id)| format!("{name} ({id})")).collect();
            return call.reply(&apps.join("\n"), false);
        }
        let app = match find(&act) {
            Ok((app, _)) => app,
            Err(why) => return call.reply(&why, true),
        };
        let allowance = (seat.thread, app.id.clone());
        if !self.allowed.contains(&allowance) {
            self.allowed.push(allowance)
        }
        let own = self.allowed.iter().filter(|(t, _)| *t == seat.thread);
        let allowed = own.map(|(_, id)| id.clone()).collect();
        if self.session.is_none() {
            let (jobs, rx) = mpsc::channel();
            let (stopped, driver) = (Arc::new(AtomicBool::new(false)), Driver::new());
            let hand = Hand {
                driver: driver.clone(),
                stopped: stopped.clone(),
                apps: vec![],
                snapshots: HashMap::new(),
                pictured: HashSet::new(),
            };
            if thread::Builder::new().spawn(move || hand.work(rx)).is_err() {
                return call.reply("The driver could not be started.", true);
            }
            system::stop_key(Some(notify.clone()));
            self.session = Some(Session {
                seat,
                stopped,
                driver,
                jobs,
            })
        }
        if let Some(session) = &self.session {
            let _ = session.jobs.send(Job {
                act,
                app,
                allowed,
                call,
            });
        }
    }
}

/// Works off the calls of one agent on a thread of its own.
struct Hand {
    driver: Driver,
    stopped: Arc<AtomicBool>,
    /// The applications the driver was started for.
    apps: Vec<String>,
    /// The last reading of each window. The numbers of its rows only count together with it.
    snapshots: HashMap<u64, String>,
    /// The windows with a picture, whose points can be used.
    pictured: HashSet<u64>,
}

type Answer = Result<(String, Option<Vec<u8>>), String>;

impl Hand {
    fn work(mut self, jobs: Receiver<Job>) {
        clear();
        for job in jobs {
            if job.call.gone() {
                continue;
            }
            let answer = self.act(&job);
            if self.stopped.load(Ordering::Acquire) {
                job.call.reply("This was stopped.", true);
                break;
            }
            match answer {
                Ok((text, Some(picture))) => job.call.reply_picture(&text, &picture),
                Ok((text, None)) => job.call.reply(&text, false),
                Err(why) => job.call.reply(&why, true),
            }
        }
        self.driver.stop()
    }

    fn going(&self) -> Result<(), String> {
        let stopped = self.stopped.load(Ordering::Acquire);
        if stopped { Err(String::new()) } else { Ok(()) }
    }

    fn act(&mut self, job: &Job) -> Answer {
        self.going()?;
        if !self.apps.contains(&job.app.id) || !self.driver.up() {
            self.snapshots.clear();
            self.pictured.clear();
            self.apps.clear();
            self.driver.start(&job.allowed, false)?;
            self.going()?;
            if !self.driver.granted()? {
                self.driver.stop();
                return Err("macOS does not allow this yet. The user sets it up in Nimbeam under Settings, Threads, Computer use.".into());
            }
            self.apps.clone_from(&job.allowed)
        }
        let (pid, windows) = self.windows(&job.app)?;
        let id = |w: &Value| w["window_id"].as_u64();
        let window = match job.act.window {
            Some(wanted) => windows.iter().find(|w| id(w) == Some(wanted)),
            None => windows.first(),
        };
        let Some((window, at)) = window.and_then(|w| Some((w, id(w)?))) else {
            let known: Vec<_> = windows.iter().map(title).collect();
            return Err(format!("There is no such window. {}", known.join(", ")));
        };
        if let Deed::Look { picture } = job.act.deed {
            let (text, picture) = self.read(pid, at, picture, false)?;
            let mut head = title(window);
            if windows.len() > 1 {
                let others = windows.iter().filter(|w| id(w) != Some(at)).map(title);
                let others: Vec<_> = others.collect();
                head.push_str(&format!("\nOther windows: {}", others.join(", ")))
            }
            return Ok((format!("{SCREEN}\n{head}\n{text}"), picture));
        }
        self.going()?;
        self.touch(&job.act.deed, pid, at)?;
        let text = match self.read(pid, at, false, true) {
            Ok((text, _)) => text,
            Err(why) => format!("The window can no longer be read. {why}"),
        };
        Ok((format!("{SCREEN}\n{}\n{text}", title(window)), None))
    }

    /// The process of an application and its windows, the front one first. Opens it if needed.
    fn windows(&self, app: &App) -> Result<(i32, Vec<Value>), String> {
        let started = Instant::now();
        let opened = system::pid(&app.id).is_none();
        if opened {
            let mut cmd = Command::new("/usr/bin/open");
            cmd.args(["-g", "-b", &app.id]).stderr(Stdio::null());
            if !cmd.status().is_ok_and(|s| s.success()) {
                return Err(format!("{} could not be opened.", app.name));
            }
        }
        loop {
            self.going()?;
            if let Some(pid) = system::pid(&app.id) {
                let mut found = self
                    .driver
                    .call("list_windows", &json!({"pid":pid}), None)?;
                if let Value::Array(mut windows) = found["windows"].take()
                    && !windows.is_empty()
                {
                    windows.sort_by_key(|w| {
                        let hidden = w["is_on_screen"] != true;
                        (hidden, Reverse(w["z_index"].as_i64()))
                    });
                    return Ok((pid, windows));
                }
            }
            if !opened || started.elapsed() > START {
                return Err(format!("{} has no open window.", app.name));
            }
            thread::sleep(Duration::from_millis(200))
        }
    }

    fn touch(&self, deed: &Deed, pid: i32, window: u64) -> Result<(), String> {
        let mut arguments = json!({"pid":pid,"window_id":window,"session":"agent"});
        let spot = |arguments: &mut Value, spot: Spot| match spot {
            Spot::Element(row) => {
                let last = self.snapshots.get(&window);
                let last = last.ok_or("Look at the window first.")?;
                arguments["element_token"] = format!("{last}:{row}").into();
                Ok::<_, String>(())
            }
            Spot::Point(x, y) => {
                if !self.pictured.contains(&window) {
                    return Err("Look at the window with a picture first.".into());
                }
                arguments["x"] = x.into();
                arguments["y"] = y.into();
                Ok(())
            }
        };
        let tool = match deed {
            Deed::Apps | Deed::Look { .. } => return Ok(()),
            Deed::Click(at, count) => {
                spot(&mut arguments, *at)?;
                arguments["count"] = (*count).into();
                "click"
            }
            Deed::Scroll(at, direction, amount) => {
                spot(&mut arguments, *at)?;
                arguments["direction"] = direction.as_str().into();
                arguments["amount"] = (*amount).into();
                "scroll"
            }
            Deed::Menu(path) => {
                arguments["path"] = path.clone().into();
                "invoke_menu"
            }
            Deed::Type(at, text) | Deed::Key(at, text) => {
                if let Some(row) = at {
                    spot(&mut arguments, Spot::Element(*row))?
                }
                self.no_secrets(pid, window)?;
                let key = matches!(deed, Deed::Key(..));
                arguments[if key { "key" } else { "text" }] = text.as_str().into();
                if key { "press_key" } else { "type_text" }
            }
        };
        self.going()?;
        self.driver.call(tool, &arguments, None).map(drop)
    }

    /// Refuses a window with a password field. The reading has a session of its own and leaves the
    /// numbers of the agent as they are.
    fn no_secrets(&self, pid: i32, window: u64) -> Result<(), String> {
        let arguments = json!({
            "pid": pid, "window_id": window, "session": "guard", "include_screenshot": false,
            "tree_format": "elements", "max_elements": 5000, "timeout_ms": 3000
        });
        let seen = self.driver.call("get_window_state", &arguments, None)?;
        let rows = seen["elements"]
            .as_array()
            .filter(|_| seen["elements_complete"] == true);
        let rows = rows.ok_or(
            "The window could not be checked for password fields. The user has to type here.",
        )?;
        if rows.iter().any(|row| row["subrole"] == "AXSecureTextField") {
            return Err("This window has a password field. The user has to type here.".into());
        }
        Ok(())
    }

    fn read(&mut self, pid: i32, window: u64, picture: bool, changes: bool) -> Answer {
        let mut arguments = json!({
            "pid": pid, "window_id": window, "session": "agent",
            "include_screenshot": picture, "screenshot_format": "jpeg"
        });
        if changes {
            arguments["since"] = "latest".into()
        }
        let path = self.driver.0.join("picture");
        let out = picture.then_some(path.as_path());
        let seen = self.driver.call("get_window_state", &arguments, out)?;
        if let Some(id) = seen["snapshot_id"].as_str() {
            self.snapshots.insert(window, id.into());
        }
        let mut text = match (seen["tree_diff"].as_str(), seen["tree_markdown"].as_str()) {
            (Some(diff), _) => match diff.split_once('\n') {
                Some((_, rows)) => format!("Changes, + new, ~ changed, - gone:\n{rows}"),
                None => "Nothing changed so far.".into(),
            },
            (_, Some(tree)) => tree.replace("invoke_menu path", "do menu"),
            _ => "The window shows no text.".into(),
        };
        if text.len() > SHOWN {
            text.truncate(text.floor_char_boundary(SHOWN));
            text.push_str("\nThe rest is left out.")
        }
        let bytes = picture.then(|| fs::read(&path).ok()).flatten();
        let _ = fs::remove_file(&path);
        if picture && bytes.is_none() {
            text.push_str("\nThere is no picture of this window now.")
        } else if picture {
            self.pictured.insert(window);
            let (w, h) = (&seen["screenshot_width"], &seen["screenshot_height"]);
            text.push_str(&format!("\nThe picture is {w} by {h}."))
        }
        Ok((text, bytes))
    }
}

fn title(window: &Value) -> String {
    let name = window["title"].as_str().unwrap_or("");
    format!("window {} \"{name}\"", window["window_id"])
}

/// A running installation with the bytes that have arrived.
struct Install(Worker<Result<(), String>>, Arc<AtomicU64>);

/// The work behind the settings of computer use.
#[derive(Default)]
pub struct SetupJob {
    install: Option<Install>,
    grant: Option<Worker<Result<bool, String>>>,
}

pub fn set_up_computer(s: &mut State, job: &mut SetupJob, notify: &Notify) {
    let on = s.settings.prefs.computer;
    let general = s.in_settings && s.page.section == Section::Threads;
    let ComputerSetup {
        installed,
        loading,
        granted,
        asking,
        problem,
        work,
    } = &mut s.computer;
    if let Some(Install(worker, count)) = &job.install {
        match worker.result() {
            Err(TryRecvError::Empty) => {
                *loading = Some(count.load(Ordering::Relaxed) as f32 / BYTES as f32)
            }
            result => {
                let result =
                    result.unwrap_or_else(|_| Err(t!("The installation ended early.").into()));
                *installed = Some(result.is_ok());
                *problem = result.err().unwrap_or_default();
                *loading = None;
                *granted = None;
                job.install = None
            }
        }
    }
    if let Some(worker) = &job.grant {
        match worker.result() {
            Err(TryRecvError::Empty) => {}
            result => {
                let result = result.unwrap_or(Ok(false));
                *granted = Some(result == Ok(true));
                *asking = false;
                job.grant = None;
                if let Err(why) = result {
                    s.notice = tr(&why).into()
                }
            }
        }
    }
    if on {
        let ready = *installed.get_or_insert_with(|| bundle().is_dir());
        match work.take() {
            Some(ComputerWork::Install) if !ready && job.install.is_none() => {
                problem.clear();
                let count = Arc::new(AtomicU64::new(0));
                let (seen, wake) = (count.clone(), notify.clone());
                let worker = Worker::start(notify, move || install(&seen, &wake));
                *loading = worker.is_ok().then_some(0.);
                job.install = worker.ok().map(|worker| Install(worker, count))
            }
            Some(ComputerWork::Grant) if ready && job.grant.is_none() => {
                job.grant = Worker::start(notify, || may_work(true)).ok();
                *asking = job.grant.is_some()
            }
            _ if ready && general && granted.is_none() && job.grant.is_none() => {
                job.grant = Worker::start(notify, || may_work(false)).ok()
            }
            _ => {}
        }
    }
    let ready = on && s.computer.installed == Some(true);
    if let Some(services) = &mut s.stage.services {
        services.computer = ready
    }
}

/// Whether the system lets the driver work. `guide` waits until the user has allowed it.
fn may_work(guide: bool) -> Result<bool, String> {
    clear();
    let driver = Driver::new();
    let begun = Instant::now();
    let result = driver.start(&[], guide).and_then(|()| {
        loop {
            let granted = driver.granted();
            if !guide || granted == Ok(true) || begun.elapsed() > GRANT {
                return granted;
            }
            thread::sleep(Duration::from_secs(1))
        }
    });
    driver.stop();
    result
}

fn install(count: &AtomicU64, notify: &Notify) -> Result<(), String> {
    let target = bundle();
    let place = target
        .parent()
        .ok_or(t!("There is no folder for the driver."))?;
    let folder = place.with_extension("new");
    let _ = fs::remove_dir_all(&folder);
    let result = unpack(&folder, count, notify).and_then(|()| {
        let _ = fs::remove_dir_all(place);
        fs::rename(&folder, place).map_err(|_| t!("The driver could not be saved.").into())
    });
    let _ = fs::remove_dir_all(&folder);
    result
}

fn unpack(folder: &Path, count: &AtomicU64, notify: &Notify) -> Result<(), String> {
    let failed = |_: io::Error| t!("The driver could not be saved.").to_owned();
    fs::create_dir_all(folder).map_err(failed)?;
    let archive = folder.join("archive");
    let mut cmd = Command::new("/usr/bin/curl");
    cmd.args([
        "--disable",
        "--silent",
        "--fail",
        "--location",
        "--proto-redir",
        "=https",
    ])
    .args([
        "--connect-timeout",
        "20",
        "--speed-time",
        "30",
        "--speed-limit",
        "1000",
        SOURCE,
    ])
    .env_clear()
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    use_proxy(&mut cmd);
    let mut child = cmd.spawn().map_err(failed)?;
    let mut file = fs::File::create(&archive).map_err(failed)?;
    let mut copied = Ok(());
    if let Some(out) = child.stdout.take() {
        let (mut out, mut part, mut told) = (out.take(BYTES + 1), vec![0; 1 << 16], 0);
        loop {
            let read = match out.read(&mut part) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) => {
                    copied = Err(error);
                    break;
                }
            };
            if let Err(error) = file.write_all(&part[..read]) {
                copied = Err(error);
                break;
            }
            let sum = count.fetch_add(read as u64, Ordering::Relaxed) + read as u64;
            if sum - told > BYTES / 100 {
                told = sum;
                notify()
            }
        }
    }
    let ended = child.wait().is_ok_and(|status| status.success());
    copied.map_err(failed)?;
    if !ended {
        return Err(t!("The download failed.").into());
    }
    let mut sum = Command::new("/usr/bin/shasum");
    let sum = sum
        .args(["-a", "256"])
        .arg(&archive)
        .output()
        .map_err(failed)?;
    if !sum.stdout.starts_with(SHA256.as_bytes()) {
        return Err(t!("The download is damaged and was removed.").into());
    }
    let mut tar = Command::new("/usr/bin/tar");
    tar.arg("-xzf").arg(&archive).arg("-C").arg(folder);
    tar.args(["--strip-components", "1", "*/CuaDriver.app"]);
    let done = tar
        .stderr(Stdio::null())
        .status()
        .map_err(failed)?
        .success();
    fs::remove_file(&archive).map_err(failed)?;
    if done && folder.join("CuaDriver.app").is_dir() {
        Ok(())
    } else {
        Err(t!("The driver could not be unpacked.").into())
    }
}
