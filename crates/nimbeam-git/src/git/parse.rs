//! 解析 `git` 的输出：状态、分支、提交的文件，以及出错时给用户看的说明。
//!
//! 各命令的输出格式见各函数的文档；本模块不启动进程，输入由 [`Git`] 的方法取回。

use std::collections::HashSet;

use super::*;

/// 从 `git` 的输出里挑出失败的原因，用作给用户的说明。
///
/// 优先取 `error:`、`fatal:`、`! [rejected]`、`CONFLICT` 开头的行，没有这样的行时取第一行
/// 非空的内容。这一行以冒号结尾时，`git` 在其后列出相关的文件（每行一个，以制表符缩进，与
/// 语言无关）：最多 [`LISTED_FILES`] 个文件名接在冒号后面，其余写成省略号。进度改写的行只看
/// 最后的内容（见 [`settled`]）。
pub(crate) fn failure(output: &[u8]) -> String {
    let text = settled(&String::from_utf8_lossy(output).replace('\0', ""));
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let explains = |l: &&str| {
        let l = l.trim();
        l.starts_with("error:")
            || l.starts_with("fatal:")
            || l.starts_with("! [")
            || l.starts_with("CONFLICT")
    };
    let Some(at) = lines
        .iter()
        .position(explains)
        .or((!lines.is_empty()).then_some(0))
    else {
        return "Git failed".to_owned();
    };
    let line = lines[at]
        .trim()
        .trim_start_matches("fatal: ")
        .trim_start_matches("error: ");
    if !line.ends_with([':', '：']) {
        return line.to_owned();
    }
    let files: Vec<&str> = lines[at + 1..]
        .iter()
        .take_while(|l| l.starts_with('\t'))
        .map(|l| l.trim())
        .collect();
    let mut shown = files
        .iter()
        .take(LISTED_FILES)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    if files.len() > LISTED_FILES {
        shown.push_str(", ...");
    }
    if shown.is_empty() {
        return line.to_owned();
    }
    let gap = if line.ends_with('：') { "" } else { " " };
    format!("{line}{gap}{shown}")
}

/// [`failure`] 的说明中最多列出的文件数（个）。
const LISTED_FILES: usize = 3;

/// 返回 `git cat-file <rev>:<路径>` 以 128 退出时是否说明该版本里没有该文件。
pub(super) fn absent(stderr: &[u8], rev: &str) -> bool {
    let text = String::from_utf8_lossy(stderr);
    let path = text.lines().any(|line| {
        line.starts_with("fatal: path '")
            && [
                "' does not exist",
                "' exists on disk, but not in",
                "' is in the index, but not at stage",
            ]
            .iter()
            .any(|tail| line.contains(tail))
    });
    path || (rev == "HEAD" && text.contains("fatal: invalid object name 'HEAD'"))
}

/// 返回 `git cat-file --filters <rev>:<路径>` 以 128 退出时，`stderr` 是否为较早的 `git` 不分
/// 原因的「Not a valid object name」：版本不存在时也是这一句，要另外确认版本存在。
pub(super) fn unnamed(stderr: &[u8], rev: &str) -> bool {
    let prefix = format!("fatal: Not a valid object name {rev}:");
    String::from_utf8_lossy(stderr)
        .lines()
        .any(|line| line.starts_with(&prefix))
}

/// 返回 `text` 中各行最终显示的内容：进度（`--progress`）以回车反复改写同一行，每行只保留回车
/// 分隔的最后一段非空内容。
fn settled(text: &str) -> String {
    let lines = text.lines().map(|line| {
        (line.rsplit('\r'))
            .find(|part| !part.trim().is_empty())
            .unwrap_or_default()
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// 返回成功时 `git` 给出的结论，即输出中最后一行非空的内容。
pub(super) fn summary(output: &[u8]) -> String {
    let text = settled(&String::from_utf8_lossy(output));
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// 解析 `%(upstream:track,nobracket)`（`ahead 3, behind 1`、`ahead 2`、`gone`、空）成领先、
/// 落后上游的提交数。
fn parse_track(track: &str) -> (u16, u16) {
    let count = |word: &str| {
        let part = track.split(", ").find_map(|part| part.strip_prefix(word));
        let count: u64 = part.and_then(|n| n.trim().parse().ok()).unwrap_or(0);
        u16::try_from(count).unwrap_or(u16::MAX)
    };
    (count("ahead "), count("behind "))
}

/// 解析 `git for-each-ref` 的输出（每行的引用名、`*` 或空格、上游、提交号、提交时间、本机时区的
/// 提交时间、与上游的差异之间用 NUL 隔开）。
pub(super) fn parse_branches(output: &str) -> Vec<Branch> {
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for line in output.lines() {
        let mut fields = line.split('\0');
        let (Some(name), Some(head)) = (fields.next(), fields.next()) else {
            continue;
        };
        let upstream = fields.next().filter(|u| !u.is_empty()).map(str::to_owned);
        let oid = fields.next().unwrap_or_default().to_owned();
        let time = fields
            .next()
            .and_then(|t| t.parse().ok())
            .unwrap_or_default();
        let date = fields.next().unwrap_or_default().to_owned();
        let (ahead, behind) = parse_track(fields.next().unwrap_or_default());
        if let Some(name) = name.strip_prefix("refs/heads/") {
            local.push(Branch {
                name: name.to_owned(),
                remote: false,
                current: head == "*",
                upstream,
                gone: false,
                oid,
                time,
                local: date,
                ahead,
                behind,
            });
        } else if let Some(name) = name.strip_prefix("refs/remotes/") {
            if name.ends_with("/HEAD") {
                continue;
            }
            remote.push(Branch {
                name: name.to_owned(),
                remote: true,
                current: false,
                upstream: None,
                gone: false,
                oid,
                time,
                local: date,
                ahead: 0,
                behind: 0,
            });
        }
    }
    local.sort_by(|a, b| a.name.cmp(&b.name));
    remote.sort_by(|a, b| a.name.cmp(&b.name));
    local.extend(remote);
    let known: HashSet<String> = local.iter().map(|b| b.name.clone()).collect();
    for branch in &mut local {
        let gone = branch.upstream.as_deref().is_some_and(|upstream| {
            let name = upstream
                .strip_prefix("remotes/")
                .or_else(|| upstream.strip_prefix("heads/"))
                .unwrap_or(upstream);
            !known.contains(name)
        });
        if gone {
            branch.upstream = None;
            branch.gone = true;
        }
    }
    local
}

/// 返回运行 `git` 失败的原因说明，用于展示给用户。
pub(crate) fn describe(error: &RunError) -> String {
    match error {
        RunError::Spawn(e) => format!("Couldn't run Git ({e})"),
        other => format!("git {other}"),
    }
}

/// 解析 `git diff-tree --raw --numstat -z` 的输出。
pub(super) fn parse_diff_tree(output: &[u8], root: &Path) -> Vec<CommitFile> {
    let mut fields = output.split(|b| *b == 0).peekable();
    let path = path_in(root);
    let mut files = Vec::new();
    while let Some(raw) = fields.next_if(|f| f.first() == Some(&b':')) {
        let status = raw.rsplit(|b| *b == b' ').next().unwrap_or_default();
        let change = match status.first() {
            Some(b'A' | b'C') => Change::Added,
            Some(b'D') => Change::Deleted,
            Some(b'R') => Change::Renamed,
            _ => Change::Modified,
        };
        let Some(first) = fields.next() else { break };
        let (from, to) = if matches!(status.first(), Some(b'R' | b'C')) {
            let Some(to) = fields.next() else { break };
            (Some(path(first)), path(to))
        } else {
            (None, path(first))
        };
        files.push(CommitFile {
            path: to,
            from: from.filter(|_| change == Change::Renamed),
            change,
            lines: None,
        });
    }
    for file in &mut files {
        let Some(count) = fields.next() else { break };
        let mut parts = count.splitn(3, |b| *b == b'\t');
        let number = |part: Option<&[u8]>| std::str::from_utf8(part?).ok()?.parse().ok();
        let (added, removed) = (number(parts.next()), number(parts.next()));
        if parts.next().is_some_and(<[u8]>::is_empty) {
            fields.next();
            fields.next();
        }
        file.lines = added.zip(removed);
    }
    files
}

/// 解析 `git diff --numstat -z` 的输出，返回各文件的文本增删行数。
pub(super) fn parse_numstat(output: &[u8], root: &Path) -> HashMap<PathBuf, (usize, usize)> {
    let mut stats = HashMap::new();
    let mut fields = output.split(|b| *b == 0);
    let path = path_in(root);
    while let Some(record) = fields.next() {
        if record.is_empty() {
            break;
        }
        let mut parts = record.splitn(3, |b| *b == b'\t');
        let number = |part: Option<&[u8]>| std::str::from_utf8(part?).ok()?.parse::<usize>().ok();
        let (added, removed) = (number(parts.next()), number(parts.next()));
        let Some(rest) = parts.next() else {
            continue;
        };
        let target = if rest.is_empty() {
            let Some(_old) = fields.next() else { break };
            let Some(new) = fields.next() else { break };
            new
        } else {
            rest
        };
        if let (Some(added), Some(removed)) = (added, removed)
            && (added > 0 || removed > 0)
        {
            stats.insert(path(target), (added, removed));
        }
    }
    stats
}

/// 解析 `git grep -c -z` 的输出，返回各文件按新增计的行数；行数为 0 的文件不记入。
pub(super) fn parse_grep_counts(
    mut output: &[u8],
    root: &Path,
) -> HashMap<PathBuf, (usize, usize)> {
    let mut stats = HashMap::new();
    let path_of = path_in(root);
    while let Some(nul) = output.iter().position(|&b| b == 0) {
        let (path, rest) = (&output[..nul], &output[nul + 1..]);
        let Some(end) = rest.iter().position(|&b| b == b'\n') else {
            break;
        };
        let count = std::str::from_utf8(&rest[..end])
            .ok()
            .and_then(|n| n.parse().ok());
        if let Some(added) = count.filter(|&n: &usize| n > 0) {
            stats.insert(path_of(path), (added, 0));
        }
        output = &rest[end + 1..];
    }
    stats
}

/// 去掉提交信息草稿 `text` 末尾 `git` 附加的冲突文件列表，连同列表之前的分隔线。
pub(super) fn without_conflict_list(text: &str) -> &str {
    let scissors = "\n# ------------------------ >8 ------------------------\n";
    (["\n# Conflicts:\n", scissors].into_iter())
        .filter_map(|line| text.rfind(line))
        .filter(|&at| text[at + 1..].lines().all(|l| l.starts_with('#')))
        .min()
        .map_or(text, |at| &text[..at])
}

/// 解析 `git status --porcelain=v2 -z --branch` 的输出。
///
/// 路径相对于 `root`，返回的是绝对路径。
pub fn parse_status(output: &[u8], root: &Path) -> Option<Status> {
    let mut status = Status::default();
    let mut fields = output.split(|b| *b == 0).filter(|f| !f.is_empty());
    let path = path_in(root);

    while let Some(field) = fields.next() {
        let text = field;
        match text.first()? {
            b'#' => parse_header(text, &mut status),
            b'1' => {
                // 1 XY sub mH mI mW hH hI path
                let mut parts = text.splitn(9, |b| *b == b' ');
                let xy = parts.nth(1)?;
                let sub = parts.next()?;
                let rest = parts.nth(5)?;
                push_entry(&mut status, entry(path(rest), None, xy, sub)?);
            }
            b'2' => {
                // 2 XY sub mH mI mW hH hI Xscore path，后面的一个字段是原来的路径。
                let mut parts = text.splitn(10, |b| *b == b' ');
                let xy = parts.nth(1)?;
                let sub = parts.next()?;
                let rest = parts.nth(6)?;
                let from = fields.next()?;
                let from = xy.contains(&b'R').then(|| path(from));
                push_entry(&mut status, entry(path(rest), from, xy, sub)?);
            }
            b'u' => {
                // u XY sub m1 m2 m3 mW h1 h2 h3 path
                let mut parts = text.splitn(11, |b| *b == b' ');
                let xy = parts.nth(1)?;
                let sub = parts.next()?;
                let rest = parts.nth(7)?;
                if matches!(xy, b"DU" | b"UD") {
                    status.unmarked.insert(path(rest));
                }
                let conflict = Entry {
                    path: path(rest),
                    from: None,
                    staged: None,
                    unstaged: Some(Change::Conflicted),
                    is_dir: false,
                    is_submodule: sub.starts_with(b"S"),
                };
                push_entry(&mut status, conflict);
            }
            b'?' => {
                let rest = text.get(2..)?;
                let dir = rest.strip_suffix(b"/");
                let untracked = Entry {
                    path: path(dir.unwrap_or(rest)),
                    from: None,
                    staged: None,
                    unstaged: Some(Change::Untracked),
                    is_dir: dir.is_some(),
                    is_submodule: false,
                };
                push_entry(&mut status, untracked);
            }
            b'!' if status.ignored.len() >= STATUS_LIMIT => {}
            b'!' => {
                let rest = text.get(2..)?;
                status
                    .ignored
                    .push(path(rest.strip_suffix(b"/").unwrap_or(rest)));
            }
            _ => {}
        }
    }
    Some(status)
}

/// 把一条变化记进 `status`；已有 [`STATUS_LIMIT`] 条时不再记，并标记为截断。
fn push_entry(status: &mut Status, entry: Entry) {
    if status.entries.len() < STATUS_LIMIT {
        status.entries.push(entry);
    } else {
        status.truncated = true;
    }
}

fn parse_header(line: &[u8], status: &mut Status) {
    let line = String::from_utf8_lossy(line);
    let mut words = line.split(' ').skip(1);
    match words.next() {
        Some("branch.oid") => {
            if let Some(oid) = words.next().filter(|o| *o != "(initial)") {
                status.oid = Some(oid.to_owned());
                if status.head.is_none() {
                    status.head = Some(Head::Detached(oid.chars().take(7).collect()));
                }
            }
        }
        Some("branch.head") => match words.next() {
            Some("(detached)") | None => {}
            Some(name) => status.head = Some(Head::Branch(name.to_owned())),
        },
        Some("branch.ab") => {
            for word in words {
                if let Some(n) = word.strip_prefix('+') {
                    status.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = word.strip_prefix('-') {
                    status.behind = n.parse().unwrap_or(0);
                }
            }
        }
        _ => {}
    }
}

/// `sub` 是 porcelain v2 的 sub 字段：子模块以 `S` 开头（如 `SC..`），普通条目为 `N...`。
fn entry(path: PathBuf, from: Option<PathBuf>, xy: &[u8], sub: &[u8]) -> Option<Entry> {
    let [x, y] = xy else { return None };
    Some(Entry {
        path,
        from,
        staged: Change::from_code(*x),
        unstaged: Change::from_code(*y),
        is_dir: false,
        is_submodule: sub.starts_with(b"S"),
    })
}

/// 返回把 `git` 输出的路径（相对于仓库 `root`，以 `/` 分段）换算为绝对路径的函数。
pub(super) fn path_in(root: &Path) -> impl Fn(&[u8]) -> PathBuf {
    move |bytes| root.join(bytes_to_path(bytes))
}

#[cfg(unix)]
fn bytes_to_path(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn bytes_to_path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).replace('/', "\\"))
}
