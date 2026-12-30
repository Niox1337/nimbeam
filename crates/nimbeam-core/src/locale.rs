//! The languages of the interface. Each is a file in the data folder that agents and the user
//! can write.

use crate::*;
use nimbeam_locale::{Catalogue, names};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    io,
    path::Path,
};

/// The languages that come with the app.
const BUILT_IN: [&str; 2] = ["en", "zh-Hans"];
/// How many texts an answer has at most.
const SHOWN: usize = 200;
/// The most languages, and the most bytes of the file of one.
const MOST: usize = 64;
const FILE_BYTES: u64 = 4 << 20;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Language {
    /// What its speakers call it.
    pub name: String,
    pub texts: BTreeMap<String, String>,
}

/// What a change of an agent does to a language.
#[derive(Debug)]
pub struct Translation {
    pub id: String,
    pub language: Language,
    /// What was left out and why.
    pub refused: Vec<String>,
    /// The terms to use, as the agent wrote them.
    pub words: String,
    /// Whether the user asks for the whole language.
    pub whole: bool,
}

fn is_id(id: &str) -> bool {
    (2..=35).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && id.starts_with(|c: char| c.is_ascii_alphabetic())
}

pub fn language_file(data: &str, id: &str) -> String {
    format!("{data}/locales/{id}.json")
}

fn built_in(id: &str) -> Option<Language> {
    match id {
        "en" => Some(Language {
            name: "English".into(),
            ..Language::default()
        }),
        "zh-Hans" => serde_json::from_str(nimbeam_locale::CHINESE).ok(),
        _ => None,
    }
}

/// Reads a language with all of its texts, also those that do not fit. The file of a language
/// that comes with the app has only the texts that differ.
pub fn read_language(data: &str, id: &str) -> io::Result<Language> {
    if !is_id(id) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let file = language_file(data, id);
    let path = Path::new(&file);
    let base = built_in(id);
    let Some(bytes) = bounded(path, FILE_BYTES, true) else {
        return match path.exists() {
            true => Err(io::ErrorKind::InvalidData.into()),
            false => base.ok_or_else(|| io::ErrorKind::NotFound.into()),
        };
    };
    let mut own: Language = serde_json::from_slice(&bytes)?;
    if let Some(mut base) = base {
        base.texts.append(&mut own.texts);
        own.texts = base.texts;
        if own.name.is_empty() {
            own.name = base.name
        }
    }
    Ok(own)
}

/// The ids of the languages that come with the app or are in the data folder.
fn ids(data: &str) -> Vec<String> {
    let files = std::fs::read_dir(format!("{data}/locales"));
    let names = files.into_iter().flatten().flatten().filter_map(|file| {
        let name = file.file_name().into_string().ok()?;
        Some(name.strip_suffix(".json")?.to_owned())
    });
    let mut all = BUILT_IN.map(String::from).to_vec();
    all.extend(names.filter(|name| !BUILT_IN.iter().any(|id| id.eq_ignore_ascii_case(name))));
    all
}

/// The id with the capitals of the language that is there, if there is one.
pub fn known_id(data: &str, id: &str) -> String {
    let known = ids(data).into_iter().find(|k| k.eq_ignore_ascii_case(id));
    known.unwrap_or_else(|| match id.to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "zh-hans-cn" => "zh-Hans".into(),
        _ => id.into(),
    })
}

/// The languages with their ids.
pub fn languages(data: &str) -> Vec<(String, Language)> {
    let mut all: Vec<_> = ids(data)
        .into_iter()
        .filter_map(|id| {
            let language = read_language(data, &id).ok()?;
            Some((id, language))
        })
        .collect();
    all.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    all
}

/// Puts the language of the settings into use. One that cannot be read again stays in use as it
/// was. Returns what is wrong with it.
pub fn use_language(data: &str, id: &str) -> Option<String> {
    let problem = |why: &dyn std::fmt::Display| Some(format!("locales/{id}.json: {why}"));
    let language = match read_language(data, id) {
        Ok(language) => language,
        Err(e) => {
            if nimbeam_locale::stamp().split(' ').next() != Some(id) {
                nimbeam_locale::set("", [])
            }
            return problem(&e);
        }
    };
    let shown = if language.texts.is_empty() { "" } else { id };
    nimbeam_locale::set(shown, language.fitting());
    let mut texts = language.texts.iter();
    let (key, why) = texts.find_map(|(key, text)| Some((key, fault(key, text)?)))?;
    problem(&format!("{key:?} {why}"))
}

pub fn save_language(data: &str, id: &str, language: &Language) -> io::Result<()> {
    std::fs::create_dir_all(format!("{data}/locales"))?;
    let mut own = language.clone();
    if let Some(base) = built_in(id) {
        own.texts
            .retain(|key, text| base.texts.get(key) != Some(text))
    }
    let text = serde_json::to_string_pretty(&own)? + "\n";
    write_whole(&language_file(data, id), &text)
}

impl Language {
    /// The texts that can be shown.
    fn fitting(&self) -> impl Iterator<Item = (&str, &str)> {
        let all = self.texts.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        all.filter(|(key, text)| fault(key, text).is_none())
    }

    /// The texts of the interface that are still English.
    pub fn missing(&self, all: &Catalogue) -> Vec<String> {
        let known: HashSet<_> = self.fitting().map(|(key, _)| key).collect();
        let rest = all.all().filter(|t| !known.contains(t));
        rest.map(str::to_owned).collect()
    }

    /// Adds the translations that fit and that it does not have yet.
    pub fn take(&mut self, texts: &[(String, String)]) {
        for (key, text) in texts {
            let own = self.texts.get(key);
            if own.is_none_or(|own| fault(key, own).is_some()) && fault(key, text).is_none() {
                self.texts.insert(key.clone(), text.clone());
            }
        }
    }
}

/// Why a translation cannot be used.
fn fault(key: &str, text: &str) -> Option<&'static str> {
    if names(key) != names(text) {
        Some("does not have the same names in braces")
    } else if text.chars().count() > key.chars().count() * 4 + 40 {
        Some("is too long")
    } else if text.chars().any(|c| c.is_control() && c != '\n')
        || text.contains('\n') && !key.contains('\n')
        || text
            .chars()
            .any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        Some("has characters that a label cannot show")
    } else {
        None
    }
}

/// Reads the change of an agent. Only one language changes at a time.
pub fn translate(data: &str, change: &Value) -> Result<Translation, String> {
    let nothing = |why: &str| Err(format!("Nothing was changed: {why}."));
    let rows = change.as_object().filter(|rows| rows.len() == 1);
    let Some((id, row)) = rows.and_then(|rows| rows.iter().next()) else {
        return nothing(
            r#"send one language, as {"change": {"languages": {"zh-Hans": {"name": "简体中文"}}}}"#,
        );
    };
    if !is_id(id) {
        return nothing("the id of a language is a tag such as zh-Hans or fr");
    }
    let id = &known_id(data, id);
    if id == "en" {
        return nothing("English is there already, choose it as prefs.language");
    }
    let base = built_in(id);
    let old = match read_language(data, id) {
        Ok(old) => Some(old),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return nothing(&format!("locales/{id}.json cannot be read, {e}")),
    };
    if old.is_none() && languages(data).len() >= MOST {
        return nothing("there are too many languages");
    }
    let odd = row.as_object().is_none_or(|row| {
        row.iter().any(|(field, value)| match field.as_str() {
            "name" => !value.is_string(),
            "texts" | "words" => !value.is_object(),
            _ => true,
        })
    });
    if odd {
        return nothing(
            "a language has only a name, words and texts, and only the user can remove one",
        );
    }
    let mut language = old.unwrap_or_default();
    if let Some(name) = row["name"].as_str() {
        language.name = name.trim().into()
    }
    let length = language.name.chars().count();
    if !(1..=40).contains(&length) || fault("", &language.name).is_some() {
        return nothing("name is what the speakers of the language call it, in a few words");
    }
    let all = Catalogue::new();
    let known: HashSet<_> = all.all().collect();
    let (mut refused, mut kept) = (Vec::new(), false);
    let empty = serde_json::Map::new();
    for (key, text) in row["texts"].as_object().unwrap_or(&empty) {
        let Some(text) = text.as_str().filter(|_| known.contains(key.as_str())) else {
            refused.push(format!("{key:?} is not a text of Nimbeam"));
            continue;
        };
        if text.trim().is_empty() {
            kept = true;
            match base.as_ref().and_then(|base| base.texts.get(key)) {
                Some(text) => language.texts.insert(key.clone(), text.clone()),
                None => language.texts.remove(key),
            };
            continue;
        }
        if let Some(why) = fault(key, text) {
            refused.push(format!("the text for {key:?} {why}"));
            continue;
        }
        kept = true;
        language.texts.insert(key.clone(), text.into());
    }
    refused.truncate(20);
    if !kept && !refused.is_empty() {
        return nothing(&refused.join(", "));
    }
    Ok(Translation {
        id: id.clone(),
        language,
        refused,
        words: row.get("words").map(Value::to_string).unwrap_or_default(),
        whole: row["texts"]
            .as_object()
            .is_none_or(|texts| texts.is_empty()),
    })
}

/// What an agent reads after a change of a language.
pub fn translated(work: &Translation) -> String {
    let missing = work.language.missing(&Catalogue::new());
    let mut out = String::from("Saved.");
    if !work.refused.is_empty() {
        out.push_str(&format!(" Left out: {}.", work.refused.join(", ")))
    }
    if !missing.is_empty() {
        let shown = json!(missing[..missing.len().min(SHOWN)]);
        out.push_str(&format!(
            " {} texts are still English: {shown}",
            missing.len()
        ))
    }
    out
}

/// The languages for an agent that reads the topic.
pub(crate) fn language_list(data: &str) -> String {
    let all = Catalogue::new();
    let others = languages(data).into_iter().filter(|(id, _)| id != "en");
    let rows = others.map(|(id, language)| {
        let left = language.missing(&all).len();
        format!("\n{id}: {}, {left} texts left", language.name)
    });
    format!(
        "{} texts in all.{}",
        all.all().count(),
        rows.collect::<String>()
    )
}
