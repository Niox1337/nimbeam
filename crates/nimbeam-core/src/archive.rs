use crate::*;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

const PACKED: &str = ".json.zst";

/// Keeps a packed file from being published while its thread is restored or deleted.
fn gate() -> MutexGuard<'static, ()> {
    static GATE: Mutex<()> = Mutex::new(());
    GATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn archive_path(dir: &str, id: u64) -> String {
    format!("{dir}/../archive/{id}.json")
}

/// Whether the archive has a thread with this id.
pub fn in_archive(dir: &str, id: u64) -> bool {
    let path = archive_path(dir, id);
    fs::symlink_metadata(format!("{path}.zst")).is_ok() || fs::symlink_metadata(path).is_ok()
}

/// Publish the destination before removing the source, preserving both on collision.
fn move_thread(from: &str, to: &str, id: u64) -> io::Result<()> {
    verify_thread(from, id)?;
    publish(from, to)?;
    match fs::remove_file(from) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub fn archive(dir: &str, id: u64) -> io::Result<()> {
    finish_saves(dir, Some(id));
    let _gate = gate();
    fs::create_dir_all(format!("{dir}/../archive"))?;
    if in_archive(dir, id) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    move_thread(&format!("{dir}/{id}.json"), &archive_path(dir, id), id)
}

pub fn archived(dir: &str) -> (Vec<Thread>, bool) {
    let (threads, skipped) = read_threads(&format!("{dir}/../archive"), true);
    (threads, skipped.any())
}

pub fn restore_archived(dir: &str, id: u64) -> io::Result<()> {
    let _gate = gate();
    fs::create_dir_all(dir)?;
    let (path, to) = (archive_path(dir, id), format!("{dir}/{id}.json"));
    let packed = format!("{path}.zst");
    if Path::new(&path).try_exists()? {
        move_thread(&path, &to, id)?;
    } else {
        verify_thread(&packed, id)?;
        atomic_write(&to, &stored(&packed)?, || Ok(true), true)?;
    }
    // The age of the file decides when the thread is archived by itself again.
    let file = fs::OpenOptions::new().write(true).open(&to);
    let _ = file.and_then(|f| f.set_modified(SystemTime::now()));
    remove_if_there(&packed)
}

pub fn delete_archived(dir: &str, id: u64) -> io::Result<()> {
    let _gate = gate();
    let path = archive_path(dir, id);
    let packed = format!("{path}.zst");
    if Path::new(&path).try_exists()? {
        verify_thread(&path, id)?;
        fs::remove_file(path)?;
        remove_if_there(&packed)?
    } else {
        verify_thread(&packed, id)?;
        fs::remove_file(packed)?
    }
    forget_listed(dir, id);
    Ok(())
}

fn remove_if_there(path: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Whether the saved conversation has not changed for `age`.
pub fn unchanged_for(dir: &str, id: u64, age: Duration) -> bool {
    is_older(Path::new(&format!("{dir}/{id}.json")), age)
}

fn is_older(path: &Path, age: Duration) -> bool {
    let changed = fs::symlink_metadata(path).and_then(|m| m.modified()).ok();
    changed
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|e| e > age)
}

fn archive_files(dir: &str, end: &str) -> Vec<(u64, PathBuf)> {
    let files = fs::read_dir(format!("{dir}/../archive"));
    let files = files.into_iter().flatten().flatten();
    files
        .filter_map(|file| {
            let id = file.file_name().to_str()?.strip_suffix(end)?.parse().ok()?;
            Some((id, file.path()))
        })
        .collect()
}

/// Compresses every archived thread.
pub fn pack_archive(dir: &str) {
    for (id, path) in archive_files(dir, ".json") {
        if let Some(path) = path.to_str() {
            let _ = pack(path, id);
        }
    }
}

/// Higher levels save about 3 percent more and take 25 times as long.
pub(crate) fn compress(text: &[u8]) -> io::Result<Vec<u8>> {
    zstd::bulk::compress(text, 12)
}

fn pack(path: &str, id: u64) -> io::Result<()> {
    verify_thread(path, id)?;
    let text = fs::read(path)?;
    let small = compress(&text)?;
    let packed = format!("{path}.zst");
    let _gate = gate();
    if fs::read(path)? != text {
        return Ok(());
    }
    if !Path::new(&packed).try_exists()? {
        atomic_write(&packed, &small, || Ok(true), true)?;
    }
    if stored(&packed)? != text {
        return Err(io::ErrorKind::InvalidData.into());
    }
    fs::remove_file(path)
}

/// The threads that were compressed more than `age` ago.
pub fn expired(dir: &str, age: Duration) -> Vec<(u64, PathBuf)> {
    let mut files = archive_files(dir, PACKED);
    files.retain(|(_, path)| is_older(path, age));
    files
}

/// Deletes the threads that were compressed more than `age` ago. Returns their ids and folders,
/// and the number of those that are still there.
pub fn delete_expired(
    dir: &str,
    age: Duration,
    include: impl Fn(u64) -> bool,
) -> (Vec<(u64, String)>, usize) {
    let mut old = expired(dir, age);
    old.retain(|(id, _)| include(*id));
    let count = old.len();
    let delete = |(id, path): (u64, PathBuf)| {
        let home = read_listed(&path, true, &mut Vec::new())
            .ok()?
            .home()
            .into();
        delete_archived(dir, id).ok()?;
        Some((id, home))
    };
    let deleted: Vec<_> = old.into_iter().filter_map(delete).collect();
    let left = count - deleted.len();
    (deleted, left)
}
