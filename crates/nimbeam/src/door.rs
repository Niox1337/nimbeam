//! Lets a second start bring the window of the first one forward.
use crate::Notify;
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(1);
const OPENED: &str = "opened";

/// What a second start hands over.
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
pub struct Knock {
    key: String,
    /// The folder it was started with.
    pub folder: Option<String>,
    /// The permission of a Wayland desktop to come forward.
    pub token: Option<String>,
}

/// Waits on this computer for other starts with the same store.
pub struct Door {
    pub knocks: Receiver<Knock>,
    open: Arc<AtomicBool>,
}

impl Door {
    pub fn open(files: &[impl AsRef<Path>], notify: Notify) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let key = nimbeam_core::random_key()?;
        let address = format!("{} {key}", listener.local_addr()?.port());
        let (tx, knocks) = mpsc::channel();
        let open = Arc::new(AtomicBool::new(true));
        let answers = open.clone();
        std::thread::Builder::new().spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                if let Some((knock, mut stream)) = receive(stream)
                    && knock.key == key
                    && answers.load(Ordering::Relaxed)
                    && tx.send(knock).is_ok()
                {
                    let _ = stream.write_all(OPENED.as_bytes());
                    notify()
                }
            }
        })?;
        for file in files {
            write_private(file.as_ref(), &address)?
        }
        Ok(Self { knocks, open })
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Relaxed)
    }
}

fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let mut options = fs::File::options();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}

fn receive(stream: TcpStream) -> Option<(Knock, TcpStream)> {
    stream.set_read_timeout(Some(WAIT)).ok()?;
    stream.set_write_timeout(Some(WAIT)).ok()?;
    let mut line = String::new();
    let mut reader = BufReader::new(stream.take(65_536));
    reader.read_line(&mut line).ok()?;
    let knock = serde_json::from_str(&line).ok()?;
    Some((knock, reader.into_inner().into_inner()))
}

/// Asks the program behind a door file to show its window. False when it does not answer.
pub fn knock(file: &Path, folder: Option<&str>) -> bool {
    let ask = || -> Option<String> {
        let address = fs::read_to_string(file).ok()?;
        let (port, key) = address.split_once(' ')?;
        let address = (Ipv4Addr::LOCALHOST, port.parse().ok()?);
        let mut stream = TcpStream::connect(address).ok()?;
        stream.set_read_timeout(Some(WAIT)).ok()?;
        #[cfg(windows)]
        // SAFETY: The call passes only a number.
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
            AllowSetForegroundWindow(ASFW_ANY);
        }
        let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];
        let knock = Knock {
            key: key.into(),
            folder: folder.filter(|path| !path.is_empty()).map(String::from),
            token: token.into_iter().find_map(|name| std::env::var(name).ok()),
        };
        let line = serde_json::to_string(&knock).ok()?;
        stream.write_all(format!("{line}\n").as_bytes()).ok()?;
        let mut answer = String::new();
        stream.take(64).read_to_string(&mut answer).ok()?;
        Some(answer)
    };
    ask().is_some_and(|answer| answer == OPENED)
}
