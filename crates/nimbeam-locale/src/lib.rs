//! The texts of the interface in the language that the user has chosen.

use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    fmt::{Display, Write},
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        Mutex, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

type Texts = HashMap<&'static str, &'static str>;

static TEXTS: RwLock<Option<Texts>> = RwLock::new(None);
const LIST: &str = include_str!("../texts.json");
/// The file of the Chinese that comes with the app.
pub const CHINESE: &str = include_str!("../zh-Hans.json");
static STAMP: Mutex<String> = Mutex::new(String::new());
static ON: AtomicBool = AtomicBool::new(false);

/// A text of the interface, with values for the names in braces: `t!("Remove {name}", name)` or
/// `t!("Remove {name}", name = phone.name)`. A word that means several things says which one is
/// meant: `t!("Open" @ "state")`.
#[macro_export]
macro_rules! t {
    ($text:literal) => {
        $crate::tr($text)
    };
    ($text:literal @ $meaning:literal) => {
        $crate::meant($text, concat!($text, " @", $meaning))
    };
    ($text:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {{
        const _: () = assert!($crate::fits($text, &[$(stringify!($name)),+]), "the names differ");
        $crate::fill($text, &[$((stringify!($name), &$crate::value!($name $(= $value)?))),+])
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! value {
    ($name:ident) => {
        $name
    };
    ($name:ident = $value:expr) => {
        $value
    };
}

/// A text of the interface that is translated with `tr` where it is shown.
#[macro_export]
macro_rules! mark {
    ($text:literal) => {
        $text
    };
}

/// The text in the chosen language, or the same one when there is none.
pub fn tr(text: &str) -> &str {
    find(text).unwrap_or(text)
}

#[doc(hidden)]
pub fn meant(text: &'static str, key: &str) -> &'static str {
    find(key).unwrap_or(text)
}

thread_local! {
    static ENGLISH: Cell<bool> = const { Cell::new(false) };
}

/// Does `work` with the English texts.
pub fn in_english<R>(work: impl FnOnce() -> R) -> R {
    let before = ENGLISH.replace(true);
    let result = work();
    ENGLISH.set(before);
    result
}

fn find(text: &str) -> Option<&'static str> {
    if !ON.load(Ordering::Relaxed) || ENGLISH.get() {
        return None;
    }
    let texts = TEXTS.read().unwrap_or_else(PoisonError::into_inner);
    texts.as_ref()?.get(text).copied()
}

#[doc(hidden)]
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut rest = tr(text);
    let mut out = String::with_capacity(rest.len() + 16);
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let named = after.split_once('}').and_then(|(name, after)| {
            let value = values.iter().find(|(known, _)| *known == name)?.1;
            Some((value, after))
        });
        match named {
            Some((value, after)) => {
                let _ = write!(out, "{value}");
                rest = after
            }
            None => {
                out.push('{');
                rest = after
            }
        }
    }
    out.push_str(rest);
    out
}

/// Translates an English text that another program has made, with the values in it.
pub fn retell(text: &str) -> String {
    if stamp().is_empty() {
        return text.into();
    }
    if let Some(known) = find(text) {
        return known.into();
    }
    let all = Catalogue::new().desktop;
    let fits = all.iter().filter_map(|key| {
        let values = values(key, text)?;
        let known = key.len() - names(key).iter().map(|name| name.len() + 2).sum::<usize>();
        (known > 7).then_some((known, key, values))
    });
    let Some((_, key, values)) = fits.max_by_key(|(known, ..)| *known) else {
        return text.into();
    };
    let values: Vec<_> = values
        .iter()
        .map(|(n, v)| (*n, v as &dyn Display))
        .collect();
    fill(key, &values)
}

/// The values with which a text of the interface becomes `text`.
fn values<'a>(key: &'a str, text: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    let (start, mut key) = key.split_at(key.find('{')?);
    let mut text = text.strip_prefix(start)?;
    let mut out = Vec::new();
    while let Some((name, after)) = key.strip_prefix('{').and_then(|key| key.split_once('}')) {
        let end = after.find('{').unwrap_or(after.len());
        let (between, next) = after.split_at(end);
        let (value, rest) = match next {
            "" => (text.strip_suffix(between)?, ""),
            _ => text.split_once(between)?,
        };
        out.push((name, value));
        (key, text) = (next, rest)
    }
    Some(out)
}

/// Whether the names in braces of a text are these.
#[doc(hidden)]
pub const fn fits(text: &str, names: &[&str]) -> bool {
    let text = text.as_bytes();
    let mut used = 0;
    let mut at = 0;
    while at < text.len() {
        if text[at] == b'{' {
            let begin = at + 1;
            while at < text.len() && text[at] != b'}' {
                at += 1
            }
            let mut known = false;
            let mut n = 0;
            while n < names.len() {
                let name = names[n].as_bytes();
                let mut same = name.len() == at - begin;
                let mut i = 0;
                while same && i < name.len() {
                    same = name[i] == text[begin + i];
                    i += 1
                }
                if same {
                    known = true;
                    used |= 1 << n
                }
                n += 1
            }
            if !known {
                return false;
            }
        }
        at += 1
    }
    used == (1u32 << names.len()) - 1
}

/// Puts a language into use. English has no name.
pub fn set<'a>(id: &str, texts: impl IntoIterator<Item = (&'a str, &'a str)>) {
    let mut hash = DefaultHasher::new();
    LIST.hash(&mut hash);
    let mut all = Texts::new();
    for (key, text) in texts.into_iter().filter(|(_, text)| !text.is_empty()) {
        (key, text).hash(&mut hash);
        all.insert(keep(key), keep(text));
    }
    let on = !id.is_empty();
    let stamp = on.then(|| format!("{id} {:x}", hash.finish()));
    *STAMP.lock().unwrap_or_else(PoisonError::into_inner) = stamp.unwrap_or_default();
    *TEXTS.write().unwrap_or_else(PoisonError::into_inner) = on.then_some(all);
    ON.store(on, Ordering::Relaxed)
}

/// The language for a user who prefers these, English unless Chinese comes first.
pub fn system_language(preferred: &[String]) -> &'static str {
    let mut known = preferred.iter().filter_map(|tag| {
        let tag = tag.get(..2)?;
        ["zh", "en"]
            .into_iter()
            .find(|id| tag.eq_ignore_ascii_case(id))
    });
    match known.next() {
        Some("zh") => "zh-Hans",
        _ => "en",
    }
}

/// Names the language and its texts, or is empty for English.
pub fn stamp() -> String {
    let stamp = STAMP.lock().unwrap_or_else(PoisonError::into_inner);
    stamp.clone()
}

/// The texts that phones show in the language in use.
pub fn phone_texts() -> BTreeMap<String, String> {
    let all = Catalogue::new().phone.into_iter();
    all.filter_map(|key| {
        let text = find(&key)?.to_owned();
        Some((key, text))
    })
    .collect()
}

/// The Chinese texts that phones show until they know the language of a computer.
pub fn chinese_for_phones() -> BTreeMap<String, String> {
    let file: serde_json::Value = serde_json::from_str(CHINESE).expect("the Chinese is valid");
    let all = Catalogue::new().phone.into_iter();
    all.filter_map(|key| {
        let text = file["texts"][&key].as_str()?.to_owned();
        Some((key, text))
    })
    .collect()
}

/// Each text is kept once for the whole run.
fn keep(text: &str) -> &'static str {
    static KEPT: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_default();
    kept.get(text).copied().unwrap_or_else(|| {
        let text: &'static str = Box::leak(text.into());
        kept.insert(text);
        text
    })
}

/// All texts of the interface: those of the computer, and those that phones show.
pub struct Catalogue {
    pub desktop: Vec<String>,
    pub phone: Vec<String>,
}

impl Catalogue {
    pub fn new() -> Self {
        let mut list: HashMap<String, Vec<String>> =
            serde_json::from_str(LIST).expect("the list of texts is valid");
        let mut take = |name| list.remove(name).unwrap_or_default();
        Self {
            desktop: take("desktop"),
            phone: take("phone"),
        }
    }

    /// Every text once.
    pub fn all(&self) -> impl Iterator<Item = &str> {
        let mut seen = HashSet::new();
        let all = self.desktop.iter().chain(&self.phone).map(String::as_str);
        all.filter(move |text| seen.insert(*text))
    }
}

impl Default for Catalogue {
    fn default() -> Self {
        Self::new()
    }
}

/// The names in braces of a text.
pub fn names(text: &str) -> HashSet<&str> {
    let parts = text.split('{').skip(1);
    parts
        .filter_map(|part| part.split_once('}'))
        .map(|(name, _)| name)
        .collect()
}
