//! The documents a turn has made, which the interface lists below its last reply.

use crate::{EntryKind, Thread, Tool, ToolLog, files::plain, local_file, media};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

/// A file below the folder of its thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Output {
    pub path: String,
    pub size: u64,
}

fn end(path: &str) -> String {
    let end = Path::new(path).extension().and_then(|end| end.to_str());
    end.unwrap_or_default().to_ascii_lowercase()
}

/// Files that are a result by themselves.
fn document(path: &str) -> bool {
    let known = [
        "pdf", "doc", "docx", "odt", "rtf", "pages", "xls", "xlsx", "ods", "csv", "tsv", "numbers",
        "ppt", "pptx", "odp", "key", "epub", "zip",
    ];
    known.contains(&end(path).as_str()) || media(path).is_some()
}

/// Files that can also be a part of the project, which count only when they are new.
fn page(path: &str) -> bool {
    matches!(end(path).as_str(), "md" | "txt" | "html" | "htm")
}

fn links(text: &str) -> impl Iterator<Item = &str> {
    text.split("](").skip(1).filter_map(|rest| {
        let rest = rest.trim_start_matches('<');
        rest.split([')', '>', '\n']).next()
    })
}

/// The names in a text that can lead to a document.
fn names(text: &str, found: &mut BTreeSet<String>) {
    let marks =
        |c: char| c.is_whitespace() || "`\"'()<>[]{}|*,;，。；：、（）「」《》“”".contains(c);
    let spans = text
        .lines()
        .flat_map(|line| line.split('`').skip(1).step_by(2));
    for name in spans.chain(links(text)).chain(text.split(marks)) {
        let name = name.trim().trim_end_matches(['.', ':', '!', '?']);
        if !name.contains("://") && (document(name) || page(name)) {
            found.insert(name.replace("%20", " "));
        }
    }
}

/// What the entries of a thread from `first` on say to have been written, and the entry that
/// shows the files.
pub fn output_names(
    t: &Thread,
    first: usize,
    log: Option<&ToolLog>,
) -> Option<(usize, Vec<String>)> {
    let shows = |kind| matches!(kind, EntryKind::Reply | EntryKind::Score);
    let last = t.entries.iter().rposition(|e| shows(e.kind))?;
    if last < first {
        return None;
    }
    let mut found = BTreeSet::new();
    for e in &t.entries[first..] {
        if e.kind == EntryKind::Reply {
            names(&e.text, &mut found)
        }
    }
    if t.entries[last].kind == EntryKind::Score {
        t.score.iter().for_each(|p| names(&p.result, &mut found))
    }
    let calls = log.into_iter().flat_map(|log| &log.details);
    let paths = calls
        .filter(|(e, _)| **e >= first)
        .flat_map(|(_, call): (_, &Tool)| &call.diffs);
    let paths = paths.map(|diff| crate::remote::inside(&t.folder, &diff.path));
    found.extend(paths.filter(|path| document(path) || page(path)));
    // A linked picture or video already shows in the reply.
    let replies = t.entries[first..]
        .iter()
        .filter(|e| e.kind == EntryKind::Reply);
    for e in replies {
        for link in links(&e.text).filter(|link| media(link).is_some()) {
            found.remove(&link.replace("%20", " "));
        }
    }
    (!found.is_empty()).then(|| (last, found.into_iter().collect()))
}

/// The files with these names that have been written since a time.
pub fn find_outputs(folder: &str, names: &[String], since_ms: u64) -> Vec<Output> {
    let since = UNIX_EPOCH + Duration::from_millis(since_ms);
    let Ok(root) = fs::canonicalize(folder) else {
        return Vec::new();
    };
    let root = plain(&root.to_string_lossy()).into_owned();
    let mut found: Vec<Output> = Vec::new();
    for name in names {
        let Some(path) = local_file(folder, name) else {
            continue;
        };
        let Ok(data) = fs::metadata(&path) else {
            continue;
        };
        let old = |time: std::io::Result<_>| time.is_ok_and(|at| at < since);
        if !data.is_file() || old(data.modified()) || page(&path) && old(data.created()) {
            continue;
        }
        let inner = path.strip_prefix(&root).unwrap_or(&path);
        let path = inner.trim_start_matches(['/', '\\']).to_owned();
        if !found.iter().any(|o| o.path == path) {
            found.push(Output {
                path,
                size: data.len(),
            })
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_what_a_turn_has_written() {
        let dir = std::env::temp_dir().join(format!("nimbeam-outputs-{}", std::process::id()));
        fs::create_dir_all(dir.join("out")).unwrap();
        let folder = dir.to_str().unwrap();
        let old = UNIX_EPOCH + Duration::from_secs(1_000);
        for name in [
            "README.md",
            "old.pdf",
            "out/table 1.xlsx",
            "report.pdf",
            "main.rs",
        ] {
            fs::write(
                dir.join(name),
                if name == "report.pdf" { "" } else { "text" },
            )
            .unwrap()
        }
        let file = fs::File::options().write(true).open(dir.join("old.pdf"));
        file.unwrap().set_modified(old).unwrap();
        let mut t = Thread {
            folder: folder.into(),
            ..Default::default()
        };
        t.push(EntryKind::Prompt, Default::default(), "Write a report");
        let text = "See `out/table 1.xlsx`, [the report](report.pdf) and old.pdf. main.rs and https://a.b/c.pdf stay.";
        t.push(EntryKind::Reply, Default::default(), text);
        let (entry, names) = output_names(&t, 0, None).unwrap();
        assert_eq!(entry, 1);
        let found = find_outputs(folder, &names, 2_000_000);
        let found: Vec<_> = found.iter().map(|o| (o.path.as_str(), o.size)).collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, [("out/table 1.xlsx", 4), ("report.pdf", 0)]);
    }
}
