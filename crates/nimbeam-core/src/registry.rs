//! Reads the registry of Windows.

use std::ptr::{null, null_mut};
use windows_sys::Win32::{Foundation::ERROR_SUCCESS, System::Registry::*};

pub const USER: HKEY = HKEY_CURRENT_USER;
pub const MACHINE: HKEY = HKEY_LOCAL_MACHINE;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A text with the variables in it replaced.
pub fn text(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut text = vec![0u16; 32768];
    let mut bytes = (text.len() * 2) as u32;
    let out = text.as_mut_ptr().cast();
    // SAFETY: Both names end with a zero and `bytes` is the size of `text`.
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            out,
            &mut bytes,
        )
    };
    // The size can be that of the text before its variables were replaced.
    let text = text.split(|unit| *unit == 0).next()?;
    (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(text))
}

/// The names of the keys in a key.
pub fn keys(root: HKEY, key: &str) -> Vec<String> {
    let mut open: HKEY = null_mut();
    // SAFETY: The path ends with a zero and `open` takes the key.
    if unsafe { RegOpenKeyExW(root, wide(key).as_ptr(), 0, KEY_READ, &mut open) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut found = Vec::new();
    for k in 0.. {
        let (mut name, mut len) = ([0u16; 256], 256);
        let none = null_mut();
        // SAFETY: `open` is open and `len` is the size of `name`.
        let status = unsafe {
            RegEnumKeyExW(
                open,
                k,
                name.as_mut_ptr(),
                &mut len,
                null(),
                none,
                null_mut(),
                null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            break;
        }
        found.push(String::from_utf16_lossy(&name[..len as usize]))
    }
    // SAFETY: `open` is open and not used again.
    unsafe { RegCloseKey(open) };
    found
}
