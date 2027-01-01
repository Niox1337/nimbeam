//! The folders in which desktop apps keep the command line program of their agent. The apps do not
//! put them on the PATH.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
pub(super) fn app_dirs(home: Option<&str>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for base in ["", home.unwrap_or_default()] {
        for app in [
            "DeepSeek Harness.app/Contents/Resources/runtime/cli/bin",
            "ChatGPT.app/Contents/Resources/codex-cli/bin",
            "Codex.app/Contents/Resources/codex-cli/bin",
        ] {
            dirs.push(format!("{base}/Applications/{app}").into())
        }
    }
    dirs
}

#[cfg(windows)]
pub(super) fn app_dirs(local: Option<&str>) -> Vec<PathBuf> {
    use crate::registry::{USER, keys, text};
    use std::{fs, path::Path};
    const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut dirs = Vec::new();
    if let Some(root) = std::env::var_os("FNM_DIR") {
        dirs.push(Path::new(&root).join(r"aliases\default"))
    }
    for id in keys(USER, APPS) {
        let key = format!(r"{APPS}\{id}");
        if !text(USER, &key, "DisplayName").is_some_and(|name| name.starts_with("DeepSeek Harness"))
        {
            continue;
        }
        let icon = text(USER, &key, "DisplayIcon").unwrap_or_default();
        let program = icon.rsplit_once(',').map_or(&*icon, |(path, _)| path);
        if let Some(folder) = Path::new(program.trim_matches('"')).parent() {
            dirs.push(folder.join(r"resources\runtime\cli\bin"))
        }
    }
    if let Some(local) = local.filter(|s| !s.is_empty()) {
        dirs.push(Path::new(local).join(r"Programs\OpenAI\Codex\bin"));
        // The app copies each version of its program to a folder of its own.
        let copies = Path::new(local).join(r"OpenAI\Codex\bin");
        let found = fs::read_dir(&copies).into_iter().flatten().flatten();
        let found = found.filter_map(|entry| {
            let dir = entry.path();
            let name = entry.file_name();
            let whole = !name.to_string_lossy().starts_with('.');
            let time = fs::metadata(dir.join("codex.exe")).ok()?.modified().ok()?;
            whole.then_some((time, dir))
        });
        dirs.extend(found.max().map(|(_, dir)| dir));
        dirs.push(copies)
    }
    dirs
}
