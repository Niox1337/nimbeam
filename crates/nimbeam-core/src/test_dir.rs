use std::{
    fs, io,
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) struct TempDir(pub String);
impl TempDir {
    pub fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::var("TMPDIR").map_err(io::Error::other)?;
        let path = format!(
            "{root}/nimbeam-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub fn timeline(&self) -> String {
        format!("{}/timeline", self.0)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
