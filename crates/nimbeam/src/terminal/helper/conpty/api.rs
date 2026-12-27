//! 伪终端接口的选择：优先使用随程序发布的 `conpty.dll`，其次使用系统接口。

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{COORD, HPCON, PSEUDOCONSOLE_INHERIT_CURSOR};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::core::HRESULT;

const PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES: u32 = 0x08;

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type Close = unsafe extern "system" fn(HPCON);

pub(super) struct Api {
    create: Create,
    pub(super) resize: Resize,
    pub(super) close: Close,
    flags: u32,
    pub(super) repaints_on_resize: bool,
}

pub(super) unsafe fn create(
    size: COORD,
    input: HANDLE,
    output: HANDLE,
    inherit_cursor: bool,
) -> io::Result<(&'static Api, HPCON)> {
    static BUNDLED: OnceLock<Option<Api>> = OnceLock::new();
    static SYSTEM: OnceLock<Option<Api>> = OnceLock::new();
    let Some(system) = SYSTEM.get_or_init(system) else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Windows 10 1809 or later is required for the terminal",
        ));
    };
    // SAFETY: caller guarantees input and output are valid pipe handles.
    if let Some(api) = BUNDLED.get_or_init(load)
        && let Ok(console) = unsafe { api.attempt(size, input, output, inherit_cursor) }
    {
        return Ok((api, console));
    }
    // SAFETY: caller guarantees input and output are valid pipe handles.
    let console = unsafe { system.attempt(size, input, output, false) };
    console
        .map(|console| (system, console))
        .map_err(io::Error::from_raw_os_error)
}

fn system() -> Option<Api> {
    // SAFETY: kernel32.dll stays loaded and exported ConPTY signatures match Win32 docs.
    unsafe {
        let name: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
        let module = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        let create = GetProcAddress(module, c"CreatePseudoConsole".as_ptr().cast())?;
        let resize = GetProcAddress(module, c"ResizePseudoConsole".as_ptr().cast())?;
        let close = GetProcAddress(module, c"ClosePseudoConsole".as_ptr().cast())?;
        Some(Api {
            create: std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create),
            resize: std::mem::transmute::<unsafe extern "system" fn() -> isize, Resize>(resize),
            close: std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(close),
            flags: 0,
            repaints_on_resize: true,
        })
    }
}

impl Api {
    unsafe fn attempt(
        &self,
        size: COORD,
        input: HANDLE,
        output: HANDLE,
        inherit_cursor: bool,
    ) -> Result<HPCON, HRESULT> {
        let mut console: HPCON = 0;
        let flags = self.flags
            | if inherit_cursor {
                PSEUDOCONSOLE_INHERIT_CURSOR
            } else {
                0
            };
        // SAFETY: caller guarantees valid handles and console points to a local HPCON.
        let result = unsafe { (self.create)(size, input, output, flags, &mut console) };
        if result < 0 { Err(result) } else { Ok(console) }
    }
}

fn load() -> Option<Api> {
    let exe = std::env::current_exe().ok()?;
    let library = bundled_library(exe.parent()?)?;
    let path: Vec<u16> = (library.as_os_str().encode_wide())
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: path is NUL-terminated and loaded only from the app or system directory.
    let module = unsafe {
        LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return None;
    }
    // SAFETY: module handle is valid and exported ConPTY symbols match Win32 signatures.
    unsafe {
        let create = GetProcAddress(module, c"ConptyCreatePseudoConsole".as_ptr().cast())?;
        let resize = GetProcAddress(module, c"ConptyResizePseudoConsole".as_ptr().cast())?;
        let close = GetProcAddress(module, c"ConptyClosePseudoConsole".as_ptr().cast())?;
        Some(Api {
            create: std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create),
            resize: std::mem::transmute::<unsafe extern "system" fn() -> isize, Resize>(resize),
            close: std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(close),
            flags: PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES,
            repaints_on_resize: false,
        })
    }
}

fn bundled_library(dir: &Path) -> Option<PathBuf> {
    let library = dir.join("conpty.dll");
    (library.is_file() && dir.join("OpenConsole.exe").is_file()).then_some(library)
}
