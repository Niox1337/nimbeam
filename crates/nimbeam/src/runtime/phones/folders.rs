//! The folders of this computer, among which a phone looks for the one of a new task.

use super::{Found, MESSAGE, Named};
use nimbeam_link::Folders;
use nimbeam_locale::t;
use std::path::{Component, Path, Prefix};

/// The most folders that are listed in one.
const MOST: usize = 2000;

/// Whether a path names a folder on the disks of this computer. The names of other computers are
/// refused before anything asks these for them.
pub(super) fn is_here(folder: &str) -> bool {
    let path = Path::new(folder);
    let disk = match path.components().next() {
        Some(Component::Prefix(prefix)) => matches!(prefix.kind(), Prefix::Disk(_)),
        first => first.is_some(),
    };
    disk && path.is_absolute() && folder.len() <= MESSAGE && !nimbeam_core::is_remote(folder)
}

/// Reads the folders in one, or in that of the user when there is no name.
pub(super) fn list(folder: &str) -> Found {
    #[cfg(windows)]
    if folder == "/" {
        return Found::Folders(disks());
    }
    if !folder.is_empty() && !is_here(folder) {
        return Found::Nothing(t!("Choose a folder of this computer.").into());
    }
    let Ok(here) = nimbeam_core::list_folders(folder) else {
        return Found::Nothing(t!("Could not open this folder.").into());
    };
    if !is_here(&here.path) {
        return Found::Nothing(t!("Choose a folder of this computer.").into());
    }
    if here.names.len() > MOST {
        return Found::Nothing(t!("Too many folders to show.").into());
    }
    let path = Path::new(&here.path);
    Found::Folders(Folders {
        up: match path.parent() {
            Some(up) => Some(up.to_string_lossy().into()),
            None => cfg!(windows).then(|| "/".into()),
        },
        list: here
            .names
            .into_iter()
            .map(|name| Named {
                id: path.join(&name).to_string_lossy().into(),
                name,
            })
            .collect(),
        path: here.path,
    })
}

#[cfg(windows)]
fn disks() -> Folders {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    /// The type of a drive that belongs to another computer.
    const REMOTE: u32 = 4;
    let disks = (b'A'..=b'Z').map(|letter| format!("{}:\\", letter as char));
    let is_own = |disk: &str| {
        let name: Vec<u16> = disk.encode_utf16().chain([0]).collect();
        // SAFETY: The name ends with a zero and outlives the call.
        unsafe { GetDriveTypeW(name.as_ptr()) != REMOTE }
    };
    Folders {
        list: disks
            .filter(|disk| is_own(disk) && Path::new(disk).is_dir())
            .map(|disk| Named {
                name: disk.clone(),
                id: disk,
            })
            .collect(),
        ..Folders::default()
    }
}
