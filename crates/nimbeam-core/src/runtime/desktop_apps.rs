//! Finds desktop apps whose maker also has a command line program.

use crate::Agent;

/// The ones of these agents whose desktop app is on this computer.
pub fn with_desktop_app(mut agents: Vec<Agent>) -> Vec<Agent> {
    let names = app_names();
    let here = |app: &&str| names.iter().any(|name| is_app(name, app));
    agents.retain(|a| a.profile().apps.iter().any(here));
    agents
}

/// Whether a name as the system lists it is that of an app, alone or with a version or an edition
/// in brackets.
fn is_app(name: &str, app: &str) -> bool {
    let Some((start, rest)) = name.split_at_checked(app.len()) else {
        return false;
    };
    let version = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit() || c == '(');
    start.eq_ignore_ascii_case(app)
        && (rest.is_empty() || rest.strip_prefix([' ', '_']).is_some_and(version))
}

#[cfg(target_os = "macos")]
fn app_names() -> Vec<String> {
    let home = super::home_dir().unwrap_or_default();
    let folders = ["/Applications".into(), format!("{home}/Applications")];
    let files = folders.iter().filter_map(|f| std::fs::read_dir(f).ok());
    let names = files.flatten().flatten().map(|f| f.file_name());
    names
        .filter_map(|n| Some(n.to_str()?.strip_suffix(".app")?.into()))
        .collect()
}

#[cfg(windows)]
fn app_names() -> Vec<String> {
    use crate::registry::{MACHINE, USER, keys, text};
    const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    const APPS_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    const PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    let mut names = keys(USER, PACKAGES);
    for (root, folder) in [(USER, APPS), (MACHINE, APPS), (MACHINE, APPS_32)] {
        let ids = keys(root, folder).into_iter();
        names.extend(ids.filter_map(|id| text(root, &format!(r"{folder}\{id}"), "DisplayName")))
    }
    names
}

#[cfg(not(any(windows, target_os = "macos")))]
fn app_names() -> Vec<String> {
    let home = super::home_dir().unwrap_or_default();
    let folders = [
        "/usr/share/applications".into(),
        "/usr/local/share/applications".into(),
        "/var/lib/flatpak/exports/share/applications".into(),
        "/var/lib/snapd/desktop/applications".into(),
        format!("{home}/.local/share/applications"),
    ];
    let files = folders.iter().filter_map(|f| std::fs::read_dir(f).ok());
    let texts = files.flatten().flatten().filter_map(|f| {
        let entry = f.path().extension().is_some_and(|e| e == "desktop");
        entry.then(|| std::fs::read_to_string(f.path()).ok())?
    });
    texts
        .filter_map(|t| {
            Some(
                t.lines()
                    .find_map(|l| l.strip_prefix("Name="))?
                    .trim()
                    .into(),
            )
        })
        .collect()
}

#[test]
fn only_the_app_itself_counts() {
    for name in [
        "Claude",
        "claude",
        "Claude 1.2.3",
        "Claude (User)",
        "Claude_1.2.3.0_x64__pzs8sxrjxfjjc",
    ] {
        assert!(is_app(name, "Claude"), "{name}")
    }
    for name in ["Claude Code URL Handler", "Claudette", "Clau", "克劳德"] {
        assert!(!is_app(name, "Claude"), "{name}")
    }
}
