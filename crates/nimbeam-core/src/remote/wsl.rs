//! The Linux distributions that run on Windows through WSL.

use winc_backend::Target;

/// The distributions of the user, the default one first. Reads them without starting `wsl.exe`,
/// which would offer to install WSL where it is missing.
#[cfg(windows)]
pub fn distributions() -> Vec<Target> {
    use std::ptr::{null, null_mut};
    use windows_sys::{
        Win32::{
            Foundation::ERROR_SUCCESS,
            System::Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW,
                RegGetValueW, RegOpenKeyExW,
            },
        },
        w,
    };
    const LEN: usize = 256;
    let mut root: HKEY = null_mut();
    let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss");
    // SAFETY: The path ends with a zero and `root` takes the key.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, 0, KEY_READ, &mut root) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let read = |key: *const u16, name: *const u16| {
        let mut text = [0u16; LEN];
        let mut bytes = size_of_val(&text) as u32;
        let out = text.as_mut_ptr().cast();
        // SAFETY: `root` is open, both names end with a zero and `bytes` is the size of `text`.
        let status =
            unsafe { RegGetValueW(root, key, name, RRF_RT_REG_SZ, null_mut(), out, &mut bytes) };
        let text = &text[..(bytes as usize / 2).saturating_sub(1).min(LEN)];
        (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(text))
    };
    let first = read(null(), w!("DefaultDistribution"));
    let mut found = Vec::new();
    for k in 0.. {
        let (mut key, mut len) = ([0u16; LEN], LEN as u32);
        let (name, none) = (key.as_mut_ptr(), null_mut());
        // SAFETY: `root` is open and `len` is the size of `key`.
        let status = unsafe {
            RegEnumKeyExW(
                root,
                k,
                name,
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
        let name = read(key.as_ptr(), w!("DistributionName"));
        // Docker keeps no projects in its own distributions.
        let name = name.filter(|name| !name.starts_with("docker-desktop"));
        if let Some(target) = name.and_then(|name| Target::wsl(&name)) {
            let id = String::from_utf16_lossy(&key[..len as usize]);
            let at = if first.as_ref() == Some(&id) {
                0
            } else {
                found.len()
            };
            found.insert(at, target)
        }
    }
    // SAFETY: `root` is open and not used again.
    unsafe { RegCloseKey(root) };
    found
}

#[cfg(not(windows))]
pub fn distributions() -> Vec<Target> {
    Vec::new()
}

/// The path under which Windows shows a folder of a distribution.
pub fn wsl_share(folder: &str) -> Option<String> {
    let target = super::host_of(folder)?;
    let path = super::own_path(folder).replace('/', "\\");
    Some(format!(r"\\wsl.localhost\{}{path}", target.distro()?))
}

/// The folder on the distribution for one that Windows shows as `\\wsl.localhost\Ubuntu\home`.
pub fn wsl_folder(path: &str) -> Option<String> {
    let path = path.replace('/', "\\");
    let rest = path.strip_prefix(r"\\?\UNC\");
    let mut parts = rest.or_else(|| path.strip_prefix(r"\\"))?.split('\\');
    let share = parts.next()?.to_ascii_lowercase();
    if share != "wsl.localhost" && share != "wsl$" {
        return None;
    }
    let target = Target::wsl(parts.next()?)?;
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    Some(super::remote_folder(
        &target,
        &format!("/{}", parts.join("/")),
    ))
}
