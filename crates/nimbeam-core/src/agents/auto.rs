use serde_json::Value;
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

/// What a tool call wants to do, where Nimbeam can tell that from the call.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Wish {
    /// A shell command and the folder it runs in, or nothing for the one of the thread.
    Run(String, String),
    Read(Vec<String>),
    Edit(Vec<String>),
}

/// Commands that only read, whatever their arguments are.
const READERS: [&str; 24] = [
    "basename", "cat", "cmp", "cut", "diff", "dirname", "du", "echo", "egrep", "false", "fgrep",
    "find", "grep", "head", "ls", "nl", "pwd", "realpath", "rg", "stat", "tail", "true", "wc",
    "which",
];
const WINDOWS_READERS: [&str; 7] = [
    "dir",
    "findstr",
    "get-childitem",
    "get-content",
    "get-location",
    "select-string",
    "type",
];

/// Reads the input of a tool of this kind. A field it does not know leaves the answer to the user.
/// `paths` are the files the agent has named beside it.
pub(crate) fn wish(kind: &str, input: &Value, mut paths: Vec<String>) -> Option<Wish> {
    let (mut command, mut folder) = (String::new(), String::new());
    for (name, value) in input.as_object()? {
        let text = value.as_str();
        match (kind, name.as_str()) {
            (
                _,
                "description"
                | "justification"
                | "sandbox_permissions"
                | "toolAction"
                | "toolSummary",
            ) => {}
            ("execute", "timeout" | "timeoutMs" | "WaitMsBeforeAsync") => {}
            ("execute", "command" | "CommandLine") => command = text?.into(),
            ("execute", "workdir" | "Cwd") => folder = text?.into(),
            ("edit" | "read" | "search", "path" | "filePath" | "file_path") => {
                paths.push(text?.into())
            }
            ("read" | "search", "offset" | "limit" | "pattern" | "include") => {}
            ("edit", "input" | "patchText") => patched(text?, &mut paths)?,
            (
                "edit",
                "content" | "edits" | "oldString" | "newString" | "replaceAll" | "old_string"
                | "new_string" | "replace_all",
            ) => {}
            _ => return None,
        }
    }
    match kind {
        "execute" if !command.is_empty() => Some(Wish::Run(command, folder)),
        "edit" if !paths.is_empty() => Some(Wish::Edit(paths)),
        "read" | "search" if !paths.is_empty() => Some(Wish::Read(paths)),
        _ => None,
    }
}

/// Adds the files of a patch. One that deletes a file has no answer.
fn patched(patch: &str, paths: &mut Vec<String>) -> Option<()> {
    for line in patch.lines() {
        let header = line.trim();
        if !header.starts_with("***") {
            if line.is_empty() || line.starts_with(['+', '-', ' ', '@']) {
                continue;
            }
            return None;
        }
        let named = ["*** Add File: ", "*** Update File: ", "*** Move to: "];
        if let Some(path) = named.iter().find_map(|start| header.strip_prefix(start)) {
            paths.push(path.into())
        } else if !matches!(
            header,
            "*** Begin Patch" | "*** End Patch" | "*** End of File"
        ) {
            return None;
        }
    }
    Some(())
}

impl Wish {
    /// Whether it only reads in the folder or edits ordinary files there.
    pub fn is_harmless(&self, folder: &str) -> bool {
        let Ok(root) = fs::canonicalize(folder) else {
            return false;
        };
        // A folder around the home folder holds keys and the settings of other programs.
        let home = crate::runtime::locate::home_dir();
        let home = home.and_then(|home| fs::canonicalize(home).ok());
        if home.is_some_and(|home| home.starts_with(&root)) {
            return false;
        }
        let place = |path: &String| place(&root, &root, path);
        match self {
            Self::Run(command, at) => {
                let dir = if at.is_empty() {
                    Some(root.clone())
                } else {
                    place(at)
                };
                dir.is_some_and(|dir| only_reads(command, &root, dir))
            }
            Self::Read(paths) => paths
                .iter()
                .all(|p| place(p).is_some_and(|p| !is_secret(&p))),
            Self::Edit(paths) => paths
                .iter()
                .all(|p| place(p).is_some_and(|p| is_ordinary(&root, &p))),
        }
    }
}

/// The real place of a path, if it lies in `root`. Links are followed as far as the path exists.
fn place(root: &Path, dir: &Path, path: &str) -> Option<PathBuf> {
    let odd = |c: char| c.is_control() || c.is_whitespace() && c != ' ';
    if path.is_empty() || path.starts_with(['~', '@']) || path.contains(odd) {
        return None;
    }
    // Asking for a file on a server would already sign in there.
    if cfg!(windows) && (path.contains("..") || path.starts_with(['/', '\\'])) {
        return None;
    }
    let given = Path::new(path);
    let colons = path.matches(':').count();
    if cfg!(windows) && colons > usize::from(given.is_absolute()) {
        return None;
    }
    if given.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let mut known = dir.join(given);
    let mut rest = Vec::new();
    while let Err(e) = fs::symlink_metadata(&known) {
        if !matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::InvalidFilename
        ) {
            return None;
        }
        let name = known.file_name()?.to_owned();
        let text = name.to_str()?;
        if cfg!(windows) && (text.contains([':', '~']) || text.ends_with(['.', ' '])) {
            return None;
        }
        rest.push(name);
        known.pop();
    }
    let mut real = fs::canonicalize(&known).ok()?;
    real.extend(rest.iter().rev());
    real.starts_with(root).then_some(real)
}

fn is_secret(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.is_none_or(|name| name.to_ascii_lowercase().starts_with(".env"))
}

/// Whether nothing runs or obeys the file by itself. Hidden files hold settings and hooks, a file
/// HEAD makes a folder a repository, and Windows may run a file of the folder in place of a command.
fn is_ordinary(root: &Path, path: &Path) -> bool {
    let Ok(inner) = path.strip_prefix(root) else {
        return false;
    };
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return false;
    };
    let shown = |c: Component| c.as_os_str().to_str().is_some_and(|c| !c.starts_with('.'));
    inner.components().next().is_some()
        && inner.components().all(shown)
        && !stem.eq_ignore_ascii_case("HEAD")
        && !(cfg!(windows) && is_command(&stem.to_ascii_lowercase()))
}

fn is_command(name: &str) -> bool {
    READERS.contains(&name)
        || cfg!(windows) && WINDOWS_READERS.contains(&name)
        || matches!(name, "git" | "sed" | "sort" | "uniq")
}

/// Whether the folder holds a file that Windows may run in place of the command.
fn is_shadowed(dir: &Path, name: &str) -> bool {
    let Ok(mut files) = fs::read_dir(dir) else {
        return true;
    };
    files.any(|file| {
        file.is_ok_and(|file| {
            let path = PathBuf::from(file.file_name());
            path.file_stem()
                .is_some_and(|stem| stem.eq_ignore_ascii_case(name))
        })
    })
}

/// A command with its arguments, and whether the shell fills in file names.
#[derive(Default)]
struct Words {
    list: Vec<String>,
    globs: bool,
}

/// Takes a line of plain commands apart, which `|`, `&&`, `||` and `;` may join. Anything else that
/// means something to a shell has no answer.
fn commands(line: &str) -> Option<Vec<Words>> {
    let mut all = vec![Words::default()];
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut rest = line.trim_matches(' ');
    while let Some(c) = rest.chars().next() {
        let quiet = ["2>/dev/null", "2>&1"]
            .iter()
            .find_map(|q| rest.strip_prefix(q));
        if quote.is_none()
            && word.is_none()
            && let Some(after) = quiet
            && (after.is_empty() || after.starts_with([' ', ';', '|']))
        {
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        let windows = |signs: &str| cfg!(windows) && signs.contains(c);
        if c.is_control() || windows("%^!$`") {
            return None;
        }
        if let Some(end) = quote {
            if c == end {
                quote = None
            } else if windows("&|;<>")
                || end == '\'' && windows(" ")
                || end == '"' && "$`!".contains(c)
                || end == '"' && c == '\\' && rest.starts_with(['$', '`', '"', '\\'])
            {
                return None;
            } else {
                word.get_or_insert_default().push(c)
            }
            continue;
        }
        let words = all.last_mut()?;
        match c {
            '\'' | '"' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            ' ' => words.list.extend(word.take()),
            ';' | '|' | '&' => {
                words.list.extend(word.take());
                if c != ';' && rest.starts_with(c) {
                    rest = &rest[1..]
                } else if c == '&' {
                    return None;
                }
                if words.list.is_empty() {
                    return None;
                }
                all.push(Words::default())
            }
            '$' | '`' | '(' | ')' | '{' | '}' | '<' | '>' | '#' | '!' => return None,
            '\\' if !cfg!(windows) => return None,
            ',' | '@' if cfg!(windows) => return None,
            '~' if word.as_ref().is_none_or(|w| w.ends_with(['=', ':'])) => return None,
            _ => {
                words.globs |= "*?[".contains(c);
                word.get_or_insert_default().push(c)
            }
        }
    }
    let words = all.last_mut()?;
    words.list.extend(word);
    (quote.is_none() && !words.list.is_empty()).then_some(all)
}

fn only_reads(line: &str, root: &Path, mut dir: PathBuf) -> bool {
    let Some(all) = commands(line) else {
        return false;
    };
    for words in all {
        let Some((name, args)) = words.list.split_first() else {
            return false;
        };
        let lower = name.to_ascii_lowercase();
        let name = if cfg!(windows) { &lower } else { name };
        if name == "cd" {
            let [to] = args else { return false };
            let Some(to) = place(root, &dir, to) else {
                return false;
            };
            dir = to;
            continue;
        }
        if !is_command(name)
            || cfg!(windows) && is_shadowed(&dir, name)
            || !takes(
                name,
                args,
                words.globs,
                dir == *root && dir.join(".git").exists(),
            )
            || !args.iter().all(|arg| stays(name, arg, root, &dir))
        {
            return false;
        }
    }
    true
}

/// Whether the command only reads with these arguments. `repository` tells that it runs where the
/// repository of the thread begins.
fn takes(name: &str, args: &[String], globs: bool, repository: bool) -> bool {
    let none = |starts: &[&str]| !args.iter().any(|a| starts.iter().any(|s| a.starts_with(s)));
    // Whether a short option is missing that follows links out of the folder.
    let inside = |c: char| {
        let mut short = args
            .iter()
            .filter(|a| a.starts_with('-') && !a.starts_with("--"));
        !short.any(|a| a.contains(c))
    };
    // The names that a shell fills in can be options, links and secrets.
    if globs && !matches!(name, "du" | "echo" | "ls" | "stat" | "wc") {
        return false;
    }
    match name {
        "find" => inside('L') && none(&["-exec", "-ok", "-delete", "-follow", "-fprint", "-fls"]),
        "rg" => inside('L') && none(&["--pre", "--hostname-bin", "--follow"]),
        "egrep" | "fgrep" | "grep" => inside('R') && none(&["--deref"]),
        "sort" => {
            let plain = |c: char| c.is_ascii_digit() || "-nrufbhVk,.".contains(c);
            args.iter()
                .all(|a| a.starts_with('-') && a.chars().all(plain))
        }
        "uniq" => args.iter().all(|a| a.starts_with('-')),
        "sed" => {
            let lines = |s: &String| {
                s.strip_suffix('p')
                    .is_some_and(|s| s.chars().all(|c| c.is_ascii_digit() || ",$".contains(c)))
            };
            matches!(args, [quiet, script, files @ ..] if quiet == "-n" && lines(script)
                && files.iter().all(|f| !f.starts_with('-')))
        }
        "git" => {
            let skip = usize::from(args.first().is_some_and(|a| a == "--no-pager"));
            let known = ["blame", "diff", "log", "ls-files", "show", "status"];
            repository
                && args.get(skip).is_some_and(|a| known.contains(&a.as_str()))
                && none(&["--ou", "--ext-diff"])
        }
        _ => true,
    }
}

/// Whether an argument leads to nothing outside of the folder and to no secrets.
fn stays(name: &str, arg: &str, root: &Path, dir: &Path) -> bool {
    if matches!(name, "echo" | "true" | "false") {
        return true;
    }
    let clear = |path: &str| {
        path.is_empty() || place(root, dir, path).is_some_and(|path| !is_secret(&path))
    };
    // On Windows one shell takes a backslash for a separator and another one drops it. Git names
    // the file of a commit after a colon.
    let inner = |path: &str| {
        clear(path)
            && (!cfg!(windows) || {
                let short = path.replace('\\', "");
                !short.contains("..") && (short.contains(':') || clear(&short))
            })
            && (name != "git" || path.rsplit(':').next().is_none_or(clear))
    };
    if cfg!(windows)
        && matches!(name, "dir" | "findstr" | "type")
        && arg.len() == 2
        && arg.starts_with('/')
    {
        return true;
    }
    if !arg.starts_with('-') {
        return inner(arg);
    }
    match arg.split_once('=') {
        Some((_, value)) => inner(value),
        None => !arg.contains(['/', '\\']),
    }
}
