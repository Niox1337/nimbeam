use nimbeam_locale::*;
use std::{collections::HashSet, path::Path};

/// The parts of the project whose texts phones show.
const PHONE: [&str; 3] = [
    "nimbeam/assets/phone.html",
    "nimbeam-phone/src",
    "nimbeam-link/src",
];
const DESKTOP: [&str; 5] = [
    "nimbeam-core/src",
    "nimbeam-git/src",
    "nimbeam/src",
    "nimbeam-link/src",
    "nimbeam-style/src",
];

/// Reads a string literal after its opening quote, which is the first character.
fn literal(text: &str) -> Option<(String, &str)> {
    let quote = text.chars().next().filter(|c| "\"'".contains(*c))?;
    let mut out = String::new();
    let mut rest = text[1..].chars();
    loop {
        match rest.next()? {
            c if c == quote => return Some((out, rest.as_str())),
            '\\' => match rest.next()? {
                'n' => out.push('\n'),
                '\n' => rest = rest.as_str().trim_start().chars(),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
}

fn collect(path: &Path, seen: &mut HashSet<String>, out: &mut Vec<String>) {
    if path.is_dir() {
        let mut inside: Vec<_> = path
            .read_dir()
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        inside.sort();
        return inside.iter().for_each(|path| collect(path, seen, out));
    }
    let source = std::fs::read_to_string(path).unwrap();
    let page = path.extension().is_some_and(|e| e == "html");
    let starts: &[&str] = if page {
        &["T(", "data-t=", "data-label="]
    } else {
        &["t!(", "mark!("]
    };
    let mut at = 0;
    while let Some((begin, start)) = starts
        .iter()
        .filter_map(|start| Some((source[at..].find(start)? + at, *start)))
        .min()
    {
        at = begin + start.len();
        // A longer name ends in the same letters.
        let before = source[..begin].chars().next_back().unwrap_or(' ');
        if before.is_alphanumeric() || before == '_' || before == '$' {
            continue;
        }
        let Some((mut text, rest)) = literal(source[at..].trim_start()) else {
            continue;
        };
        if let Some(meaning) = rest.trim_start().strip_prefix('@') {
            let (meaning, _) = literal(meaning.trim_start()).unwrap();
            text = format!("{text} @{meaning}")
        }
        if seen.insert(text.clone()) {
            out.push(text)
        }
    }
}

/// With `NIMBEAM_TEXTS` in the environment the list is written.
#[test]
fn the_list_has_the_texts_of_the_interface() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let gather = |parts: &[&str]| {
        let (mut seen, mut out) = (HashSet::new(), vec![]);
        for part in parts {
            collect(&here.join("..").join(part), &mut seen, &mut out)
        }
        out
    };
    let (desktop, phone) = (gather(&DESKTOP), gather(&PHONE));
    for text in desktop.iter().chain(&phone) {
        for name in names(text) {
            let good = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            assert!(good && !name.is_empty(), "{text}")
        }
    }
    if std::env::var_os("NIMBEAM_TEXTS").is_some() {
        let list = serde_json::json!({"desktop": desktop, "phone": phone});
        let list = serde_json::to_string_pretty(&list).unwrap() + "\n";
        std::fs::write(here.join("texts.json"), list).unwrap()
    } else {
        let list = Catalogue::new();
        assert!(
            list.desktop == desktop && list.phone == phone,
            "write the list anew with NIMBEAM_TEXTS=1 cargo test -p nimbeam-locale"
        )
    }
}

#[test]
fn a_language_replaces_texts_and_orders_values_anew() {
    let name = "note.txt";
    let show = || {
        t!(
            "Move {name} to {folder}",
            name,
            folder = "a".to_owned() + "{b}"
        )
    };
    assert_eq!(show(), "Move note.txt to a{b}");
    set(
        "xx",
        [
            ("Move {name} to {folder}", "{folder} <- {name} {odd}"),
            ("Open", "A"),
            ("Open @state", "B"),
            ("Empty", ""),
            ("Git could not access {path}.", "{path}: Git kann nicht"),
        ],
    );
    assert_eq!(show(), "a{b} <- note.txt {odd}");
    assert_eq!(
        (t!("Open"), t!("Open" @ "state"), t!("Empty")),
        ("A", "B", "Empty")
    );
    assert_eq!(in_english(show), "Move note.txt to a{b}");
    assert_eq!(retell("Git could not access /a/b."), "/a/b: Git kann nicht");
    assert_eq!(retell("fatal: not a repository"), "fatal: not a repository");
    set("", []);
    assert_eq!((t!("Open"), t!("Open" @ "state")), ("Open", "Open"));
}
