use crate::*;
use std::{fs, io};

/// Publish the destination before removing the source, preserving both on collision.
pub(crate) fn move_thread(from: &str, to: &str, id: u64) -> io::Result<()> {
    verify_thread(from, id)?;
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}

pub fn archived(dir: &str) -> (Vec<Thread>, bool) {
    let (threads, skipped) = read_threads(&format!("{dir}/../archive"), true);
    (threads, skipped.any())
}

pub fn restore_archived(dir: &str, id: u64) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    move_thread(
        &format!("{dir}/../archive/{id}.json"),
        &format!("{dir}/{id}.json"),
        id,
    )
}

pub fn delete_archived(dir: &str, id: u64) -> io::Result<()> {
    let path = format!("{dir}/../archive/{id}.json");
    verify_thread(&path, id)?;
    fs::remove_file(path)
}
