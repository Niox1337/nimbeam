use crate::bundle;
use crate::regular;
use nimbeam_locale::mark;
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

pub const REVEAL: &str = if cfg!(target_os = "macos") {
    mark!("Reveal in Finder")
} else if cfg!(windows) {
    mark!("Show in File Explorer")
} else {
    mark!("Show in Files")
};
fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}
pub fn reveal_only(path: &str) -> bool {
    if bundle(path)
        || path.ends_with(['.', ' '])
        || matches!(
            extension(path).as_str(),
            "command"
                | "sh"
                | "bash"
                | "zsh"
                | "fish"
                | "ksh"
                | "csh"
                | "tcsh"
                | "dash"
                | "run"
                | "bin"
                | "py"
                | "pyw"
                | "pyc"
                | "rb"
                | "pl"
                | "php"
                | "lua"
                | "tcl"
                | "js"
                | "mjs"
                | "cjs"
                | "jar"
                | "scpt"
                | "applescript"
                | "dmg"
                | "iso"
                | "webloc"
                | "inetloc"
                | "terminal"
                | "tool"
                | "exe"
                | "com"
                | "bat"
                | "cmd"
                | "msi"
                | "msp"
                | "mst"
                | "msix"
                | "appx"
                | "appinstaller"
                | "application"
                | "appref-ms"
                | "appxbundle"
                | "msixbundle"
                | "diagcab"
                | "gadget"
                | "settingcontent-ms"
                | "scr"
                | "pif"
                | "dll"
                | "cpl"
                | "msc"
                | "hta"
                | "reg"
                | "inf"
                | "ins"
                | "chm"
                | "sct"
                | "lnk"
                | "url"
                | "scf"
                | "vbs"
                | "vbe"
                | "jse"
                | "wsf"
                | "wsh"
                | "ps1"
                | "psm1"
                | "psd1"
                | "ps1xml"
                | "ps2"
                | "psc1"
                | "ws"
                | "wsc"
                | "vb"
                | "vba"
                | "shb"
                | "shs"
                | "website"
                | "library-ms"
                | "desktop"
                | "appimage"
                | "deb"
                | "rpm"
                | "snap"
                | "flatpak"
                | "flatpakref"
        )
    {
        return true;
    }
    let Ok(mut file) = regular(Path::new(path), true) else {
        return true;
    };
    let Ok(info) = file.metadata() else {
        return true;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if info.permissions().mode() & 0o111 != 0 {
            return true;
        }
    }
    let mut head = [0; 4];
    let n = info.len().min(4) as usize;
    if file.read_exact(&mut head[..n]).is_err() {
        return true;
    }
    head.starts_with(b"#!")
        || head.starts_with(b"MZ")
        || n == 4
            && matches!(
                u32::from_be_bytes(head),
                0x7f454c46
                    | 0xfeedface
                    | 0xfeedfacf
                    | 0xcefaedfe
                    | 0xcffaedfe
                    | 0xcafebabe
                    | 0xcafebabf
            )
}
pub(crate) fn start_task(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
#[cfg(target_os = "linux")]
pub fn gio_open(target: &str) -> bool {
    start_task(Command::new("/usr/bin/gio").args(["open", target]))
}
#[cfg(not(windows))]
pub fn reveal(path: &str) -> bool {
    #[cfg(target_os = "macos")]
    return start_task(Command::new("/usr/bin/open").args(["-R", path]));
    #[cfg(target_os = "linux")]
    {
        use std::fmt::Write;
        let mut uri = String::from("array:string:file://");
        for b in path.bytes() {
            if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
                uri.push(b as char)
            } else {
                let _ = write!(uri, "%{b:02X}");
            }
        }
        start_task(Command::new("/usr/bin/dbus-send").args([
            "--session",
            "--type=method_call",
            "--print-reply",
            "--dest=org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
            &uri,
            "string:",
        ])) || Path::new(path)
            .parent()
            .and_then(Path::to_str)
            .is_some_and(gio_open)
    }
}
/// Opens a file or folder in `app`, or in the default one, a text editor for `text`.
#[cfg(target_os = "macos")]
pub fn open_with(path: &str, app: &str, text: bool) -> bool {
    let mut command = Command::new("/usr/bin/open");
    if !app.is_empty() {
        command.args(["-a", app]);
    } else if text {
        command.arg("-t");
    }
    start_task(command.arg(path))
}
#[cfg(target_os = "macos")]
pub fn open_terminal(folder: &str) -> bool {
    open_with(folder, "Terminal", false)
}
/// Starts a program without waiting for its end.
#[cfg(target_os = "linux")]
fn start_app(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let _ = std::thread::Builder::new().spawn(move || child.wait());
    true
}
/// Opens a file or folder in `app`, or in the default one.
#[cfg(target_os = "linux")]
pub fn open_with(path: &str, app: &str, _: bool) -> bool {
    if app.is_empty() {
        gio_open(path)
    } else {
        start_app(Command::new(app).arg(path))
    }
}
#[cfg(target_os = "linux")]
pub fn open_terminal(folder: &str) -> bool {
    ["xdg-terminal-exec", "x-terminal-emulator"]
        .iter()
        .any(|app| start_app(Command::new(app).current_dir(folder)))
}
#[cfg(windows)]
pub fn open_document(path: &str) -> bool {
    unsafe extern "C" {
        fn nimbeam_open_document(bytes: *const u8, len: u64) -> i32;
    }
    // SAFETY: The call borrows this UTF-8 path and copies it before returning.
    unsafe { nimbeam_open_document(path.as_ptr(), path.len() as u64) != 0 }
}
pub fn regular_file(path: &str) -> Option<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let f = options.read(true).open(path).ok()?;
    f.metadata().ok()?.is_file().then_some(f)
}
