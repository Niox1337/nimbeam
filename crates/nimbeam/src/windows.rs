//! Opens programs, sizes the window and sets its icon on Windows.
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
    System::{
        LibraryLoader::GetModuleHandleW, SystemInformation::OSVERSIONINFOW,
        Threading::CREATE_NEW_CONSOLE,
    },
    UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};

/// Editors by name, each with its program below a folder of installed programs.
const EDITORS: [(&str, &str); 5] = [
    ("Visual Studio Code", r"Microsoft VS Code\Code.exe"),
    ("Cursor", r"cursor\Cursor.exe"),
    ("Zed", r"Zed\Zed.exe"),
    ("Winc", r"winc\winc.exe"),
    ("Sublime Text", r"Sublime Text\sublime_text.exe"),
];

fn program(tail: &str) -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs"));
    let shared = std::env::var_os("ProgramFiles").map(PathBuf::from);
    [local, shared]
        .into_iter()
        .flatten()
        .map(|dir| dir.join(tail))
        .find(|path| path.is_file())
}

pub fn installed_editors() -> Vec<String> {
    EDITORS
        .iter()
        .filter(|(_, tail)| program(tail).is_some())
        .map(|(name, _)| (*name).to_owned())
        .collect()
}

/// Opens a file or folder in `app`, or in the default one, Notepad for `text`.
pub fn open_with(path: &str, app: &str, text: bool) -> bool {
    let program = match app {
        "" if text => "notepad.exe".into(),
        "" => "explorer.exe".into(),
        _ => EDITORS
            .iter()
            .find(|(name, _)| *name == app)
            .and_then(|(_, tail)| program(tail))
            .unwrap_or_else(|| app.into()),
    };
    Command::new(program).arg(path).spawn().is_ok()
}

/// Opens Windows Terminal, or PowerShell where it is not installed.
pub fn open_terminal(folder: &str) -> bool {
    Command::new("wt.exe")
        .args(["-d", "."])
        .current_dir(folder)
        .spawn()
        .or_else(|_| {
            Command::new("powershell.exe")
                .current_dir(folder)
                .creation_flags(CREATE_NEW_CONSOLE)
                .spawn()
        })
        .is_ok()
}

/// Runs a program in a console window of its own.
pub fn open_console((program, args): (String, Vec<String>)) -> bool {
    let mut command = Command::new(program);
    command.args(args).creation_flags(CREATE_NEW_CONSOLE);
    command.spawn().is_ok()
}

pub fn reveal(path: &str) -> bool {
    Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.replace('/', "\\")))
        .spawn()
        .is_ok()
}

/// The window size that fits beside the taskbar, at most `size`.
pub fn fitting(size: (f32, f32)) -> (f32, f32) {
    let mut area = RECT::default();
    // SAFETY: The call writes the work area to a live rectangle.
    if unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) } == 0 {
        return size;
    }
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    (size.0.min(w as f32 - 32.), size.1.min(h as f32 - 64.))
}

/// Whether the system rounds the corners of windows, as Windows 11 does.
pub fn rounds_windows() -> bool {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: The structure is live and holds its own size.
    unsafe { RtlGetVersion(&mut version) == 0 && version.dwBuildNumber >= 22000 }
}

fn hwnd(ui: &cpui::Ui<'_>) -> Option<HWND> {
    use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match ui.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(window) => Some(window.hwnd.get() as HWND),
        _ => None,
    }
}

/// Restores activation and keyboard focus when the foreground window receives input without focus.
pub(crate) fn repair_focus(ui: &cpui::Ui<'_>) {
    let input = ui.input();
    let pressed =
        input.pressed || input.secondary || input.middle_pressed || input.back || input.forward;
    if !pressed && input.shortcuts.is_empty() && input.text.is_empty() {
        return;
    }
    let Some(hwnd) = hwnd(ui) else { return };
    // SAFETY: The frame runs on the thread that owns this live window.
    unsafe {
        if GetForegroundWindow() != hwnd {
            return;
        }
        SendMessageW(hwnd, WM_NCACTIVATE, 1, 0);
        SetFocus(std::ptr::null_mut());
        if GetForegroundWindow() == hwnd {
            SetFocus(hwnd);
        }
    }
    // winit buffers focus events until the frame callback returns.
    ui.waker().wake();
}

/// Rounds the corners of the window and shows the icon of the program on it and its taskbar button.
pub fn dress_window(ui: &cpui::Ui<'_>) {
    let Some(hwnd) = hwnd(ui) else { return };
    let round = DWMWCP_ROUND;
    // SAFETY: The window is live, and the value has the size given with it.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
    }
    for (kind, w, h) in [
        (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
        (ICON_BIG, SM_CXICON, SM_CYICON),
    ] {
        // SAFETY: The window is live, and a shared icon lasts as long as the program.
        unsafe {
            let icon = LoadImageW(
                GetModuleHandleW(std::ptr::null()),
                std::ptr::without_provenance(1),
                IMAGE_ICON,
                GetSystemMetrics(w),
                GetSystemMetrics(h),
                LR_SHARED,
            );
            SendMessageW(hwnd, WM_SETICON, kind as _, icon as _);
        }
    }
}
