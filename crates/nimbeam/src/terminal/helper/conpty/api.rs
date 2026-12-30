//! 系统的伪终端接口。

use std::io;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{COORD, HPCON};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::core::HRESULT;

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type Close = unsafe extern "system" fn(HPCON);

pub(super) struct Api {
    create: Create,
    pub(super) resize: Resize,
    pub(super) close: Close,
}

pub(super) unsafe fn create(
    size: COORD,
    input: HANDLE,
    output: HANDLE,
) -> io::Result<(&'static Api, HPCON)> {
    static SYSTEM: OnceLock<Option<Api>> = OnceLock::new();
    let Some(system) = SYSTEM.get_or_init(system) else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            nimbeam_locale::mark!("Windows 10 1809 or later is required for the terminal"),
        ));
    };
    let mut console: HPCON = 0;
    // SAFETY: caller guarantees valid handles and console points to a local HPCON.
    let result = unsafe { (system.create)(size, input, output, 0, &mut console) };
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok((system, console))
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
        })
    }
}
