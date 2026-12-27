use super::{GitError, Repository};
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const PREFIX: &str = "tmp_nimbeam-";
const DAY: Duration = Duration::from_secs(86400);

/// A folder in the object folder of a repository that holds new objects until all are written.
/// Dropping it removes them.
pub(super) struct Staging {
    folder: PathBuf,
    objects: PathBuf,
}

impl Repository {
    /// The index file and the object folder of the repository.
    pub(super) fn git_paths(&self, until: u64) -> Result<[String; 2], GitError> {
        let root = self.within(until, &["rev-parse", "--show-toplevel"], "")?;
        let args = ["rev-parse", "--git-path", "index", "--git-path", "objects"];
        let paths = self.at(root.clone()).within(until, &args, "")?;
        let (index, objects) = paths
            .split_once('\n')
            .ok_or_else(|| GitError::access(&root))?;
        let place = |path| Path::new(&root).join(path).to_string_lossy().into_owned();
        Ok([place(index), place(objects)])
    }

    /// The same repository with its new objects kept apart from the others.
    pub(super) fn staged(&self, objects: &str) -> Result<(Self, Staging), GitError> {
        let objects = PathBuf::from(objects);
        remove_old(&objects);
        let name = format!("{PREFIX}{}", &crate::random_key()?[..8]);
        let folder = objects.join(name);
        fs::create_dir(&folder).map_err(|_| GitError::access(&folder.to_string_lossy()))?;
        let staging = Staging { folder, objects };
        let text = |path: &Path| match path.to_str() {
            Some(text) => Ok(text.to_owned()),
            None => Err(GitError::access(&path.to_string_lossy())),
        };
        // In quotes, a path can contain the character that separates paths.
        let known = text(&staging.objects)?
            .replace('\\', r"\\")
            .replace('"', "\\\"");
        let staged = Self {
            staging: Some((text(&staging.folder)?, format!("\"{known}\""))),
            ..self.clone()
        };
        Ok((staged, staging))
    }
}

impl Staging {
    /// Moves the objects to the others of the repository.
    pub fn keep(self) -> Result<(), GitError> {
        publish(&self.folder, &self.objects)
            .map_err(|_| GitError::access(&self.objects.to_string_lossy()))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // A program that was ended can hold its files for another moment.
        for _ in 0..20 {
            if fs::remove_dir_all(&self.folder).is_ok() || !self.folder.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Git finds a pack by its index, which is moved last. An object that exists already is the same.
fn publish(from: &Path, to: &Path) -> io::Result<()> {
    let mut paths = Vec::new();
    for item in fs::read_dir(from)? {
        paths.push(item?.path());
    }
    paths.sort_by_key(|path| path.extension().is_some_and(|e| e == "idx"));
    for path in paths {
        let Some(name) = path.file_name() else {
            continue;
        };
        let place = to.join(name);
        if let Err(e) = fs::rename(&path, &place) {
            if path.is_dir() && place.is_dir() {
                publish(&path, &place)?
            } else if !place.is_file() {
                return Err(e);
            }
        }
    }
    Ok(())
}

/// Removes what a program that ended early has left.
fn remove_old(objects: &Path) {
    for item in fs::read_dir(objects).into_iter().flatten().flatten() {
        let modified = item.metadata().and_then(|m| m.modified()).ok();
        if item.file_name().to_string_lossy().starts_with(PREFIX)
            && modified
                .and_then(|at| at.elapsed().ok())
                .is_some_and(|age| age > DAY)
        {
            let _ = fs::remove_dir_all(item.path());
        }
    }
}
