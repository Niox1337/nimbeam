//! One running program for each store.
use super::place::same_folder;
use std::{
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

pub(super) const LOCK: &str = "open.lock";
/// How another start reaches the program that has the store.
const DOOR: &str = "open.door";
static HELD: Mutex<Vec<(PathBuf, File)>> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Vec<(PathBuf, File)>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes a store until this program ends. False when another program has it.
/// A disk without locks refuses nobody.
pub fn claim_store(folder: &str) -> bool {
    let mut held = held();
    let folder = Path::new(folder);
    if held.iter().any(|(own, _)| same_folder(own, folder)) {
        return true;
    }
    let file = fs::create_dir_all(folder).and_then(|()| {
        let mut options = File::options();
        // Windows locks no file that is only open for appending.
        options.create(true).truncate(false).write(true);
        options.open(folder.join(LOCK))
    });
    let Ok(file) = file else { return true };
    match file.try_lock() {
        Ok(()) => held.push((folder.to_owned(), file)),
        Err(TryLockError::WouldBlock) => return false,
        Err(TryLockError::Error(_)) => {}
    }
    true
}

/// Lets the next start have the stores.
pub fn release_stores() {
    held().clear()
}

/// Leaves a store that has moved away.
pub(super) fn leave_store(folder: &str) {
    let folder = Path::new(folder);
    held().retain(|(own, _)| !same_folder(own, folder));
    for name in [LOCK, DOOR] {
        let _ = fs::remove_file(folder.join(name));
    }
}

pub fn door_file(store: &str) -> PathBuf {
    Path::new(store).join(DOOR)
}

/// The door files of the stores this program has.
pub fn own_doors() -> Vec<PathBuf> {
    held().iter().map(|(own, _)| own.join(DOOR)).collect()
}

#[test]
fn a_store_belongs_to_one_program_until_it_is_released() -> std::io::Result<()> {
    let temp = crate::test_dir::TempDir::new()?;
    let store = &format!("{}/store", temp.0);
    assert!(claim_store(store) && claim_store(store));
    let other = || {
        File::options()
            .write(true)
            .open(Path::new(store).join(LOCK))
    };
    assert!(matches!(other()?.try_lock(), Err(TryLockError::WouldBlock)));
    leave_store(store);
    let first = File::create(Path::new(store).join(LOCK))?;
    first.lock()?;
    assert!(!claim_store(store));
    first.unlock()?;
    assert!(claim_store(store));
    leave_store(store);
    Ok(())
}
