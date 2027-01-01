//! The Linux distributions that run on Windows through WSL.

use winc_backend::Target;

/// The distributions of the user, the default one first. Reads them without starting `wsl.exe`,
/// which would offer to install WSL where it is missing.
#[cfg(windows)]
pub fn distributions() -> Vec<Target> {
    use crate::registry::{USER, keys, text};
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let first = text(USER, KEY, "DefaultDistribution");
    let mut found = Vec::new();
    for id in keys(USER, KEY) {
        let name = text(USER, &format!(r"{KEY}\{id}"), "DistributionName");
        // Docker keeps no projects in its own distributions.
        let name = name.filter(|name| !name.starts_with("docker-desktop"));
        if let Some(target) = name.and_then(|name| Target::wsl(&name)) {
            let at = if first.as_ref() == Some(&id) {
                0
            } else {
                found.len()
            };
            found.insert(at, target)
        }
    }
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
