use super::git::{GitError, Repository, SHARED_TRUST};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path, sync::PoisonError};

/// A repository whose own settings or hooks start programs, as the user has to see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Untrusted {
    pub root: String,
    pub items: Vec<String>,
    pub fingerprint: u64,
}

impl Repository {
    pub(super) fn require_trust(&self) -> Result<(), GitError> {
        let root = self.trust_root();
        self.git().require_trust(&root).map_err(|message| {
            let mut error = GitError::new(message);
            error.untrusted = self.git().untrusted(&root).map(|risks| {
                Box::new(Untrusted {
                    root: root.to_string_lossy().into_owned(),
                    items: risks.items.clone(),
                    fingerprint: risks.fingerprint,
                })
            });
            error
        })
    }
}

fn trusted_file(data: &str) -> String {
    format!("{data}/trusted.json")
}

fn read_trusted(data: &str) -> BTreeMap<String, u64> {
    fs::read(trusted_file(data))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn note(root: &str, fingerprint: u64) {
    SHARED_TRUST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .record(Path::new(root), fingerprint)
}

/// Load the repositories the user trusted earlier.
pub fn load_trusted(data: &str) {
    for (root, fingerprint) in read_trusted(data) {
        note(&root, fingerprint)
    }
}

/// The repositories on a host that the user trusts, with their paths there.
pub(crate) fn trusted_on(host: &crate::Target) -> Vec<(String, u64)> {
    let all = read_trusted(&crate::data_dir()).into_iter();
    all.filter(|(root, _)| crate::host_of(root).as_ref() == Some(host))
        .map(|(root, fingerprint)| (crate::own_path(&root).into_owned(), fingerprint))
        .collect()
}

pub(crate) fn trust_all(repositories: &[(String, u64)]) {
    for (root, fingerprint) in repositories {
        note(root, *fingerprint)
    }
}

/// Trust the settings and hooks the user has seen, also after a restart.
pub fn trust_repository(data: &str, repository: &Untrusted) -> std::io::Result<()> {
    note(&repository.root, repository.fingerprint);
    let mut all = read_trusted(data);
    all.insert(repository.root.clone(), repository.fingerprint);
    crate::store::write_whole(&trusted_file(data), &serde_json::to_string(&all)?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::changes::git::git_command;
    use std::{os::unix::fs::PermissionsExt, process::Command};

    #[test]
    fn trust_covers_only_the_hooks_the_user_has_seen() {
        let dir = std::env::temp_dir().join(format!("nimbeam-trust-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let folder = dir.to_str().unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q", folder])
                .status()
                .unwrap()
                .success()
        );
        let hook = dir.join(".git/hooks/pre-commit");
        let install = |text: &str| {
            fs::create_dir_all(hook.parent().unwrap()).unwrap();
            fs::write(&hook, text).unwrap();
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap()
        };
        let repo = git_command(folder, None).unwrap();
        install("#!/bin/sh\n");
        let seen = repo.require_trust().unwrap_err().untrusted.unwrap();
        assert!(seen.items.iter().any(|item| item.contains("pre-commit")));
        trust_repository(folder, &seen).unwrap();
        assert!(repo.require_trust().is_ok());
        assert_eq!(
            read_trusted(folder).get(&seen.root),
            Some(&seen.fingerprint)
        );
        install("#!/bin/sh\necho changed\n");
        assert!(repo.require_trust().is_err());
        fs::remove_dir_all(&dir).unwrap()
    }
}
