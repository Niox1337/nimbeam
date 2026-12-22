use crate::*;
use serde_json::Value;
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Balance {
    pub amounts: Vec<String>,
    pub currency: String,
    pub available: bool,
    pub missing: bool,
}

impl Default for Balance {
    fn default() -> Self {
        Self {
            amounts: Default::default(),
            currency: Default::default(),
            available: true,
            missing: Default::default(),
        }
    }
}

pub(crate) fn deepseek_balance(text: &str) -> Option<Reading> {
    let v: Value = serde_json::from_str(text).ok()?;
    let mut b = Balance {
        available: v["is_available"].as_bool()?,
        ..Default::default()
    };
    for row in v["balance_infos"].as_array()? {
        let currency = text_at(row, "currency");
        if !matches!(currency, "CNY" | "USD") {
            continue;
        }
        let value = row.get("total_balance")?;
        let amount = value.as_str().map_or_else(|| encode(value), String::from);
        if amount.parse::<f64>().is_err() {
            continue;
        }
        if b.currency.is_empty() {
            b.currency = currency.into()
        }
        b.amounts.push(format!("{currency} {amount}"));
    }
    if b.amounts.is_empty() {
        return None;
    }
    Some(Reading {
        billing: Billing::Metered,
        balance: b,
        ..Default::default()
    })
}

fn project_slug(folder: &str) -> String {
    let mut slug = String::new();
    let mut separator = false;
    for unit in folder.encode_utf16() {
        let ch = char::from_u32(unit.into()).unwrap_or(char::REPLACEMENT_CHARACTER);
        if matches!(ch, '/' | '\\' | ':') {
            if !separator && !slug.is_empty() {
                slug.push('-')
            }
            separator = true;
        } else {
            separator = false;
            if ch == '-' && slug.is_empty() {
                continue;
            }
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                slug.push(ch)
            } else {
                slug.push_str(&format!("~{unit:04X}"))
            }
        }
        if slug.len() >= 251 {
            break;
        }
    }
    if slug.is_empty() {
        slug.push_str("root")
    }
    slug.truncate(251);
    format!("--{slug}--")
}

fn session_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

const DEFAULT_MAX_OUT: u64 = 67_108_864;

fn bounded(reader: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(DEFAULT_MAX_OUT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= DEFAULT_MAX_OUT).then_some(bytes)
}

fn read_regular_bounded_nofollow(path: &Path) -> Option<Vec<u8>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > DEFAULT_MAX_OUT {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    bounded(file)
}

pub(crate) fn home_dir() -> Option<String> {
    #[cfg(windows)]
    if let Ok(profile) = env::var("USERPROFILE")
        && !profile.is_empty()
    {
        return Some(profile);
    }
    env::var("HOME").ok().filter(|home| !home.is_empty())
}

fn deepseek_log(folder: &str, id: &str) -> Option<Context> {
    if !session_uuid(id) {
        return None;
    }
    let cwd = fs::canonicalize(folder).ok()?;
    let home = PathBuf::from(home_dir()?);
    let root = env::var("DSH_HOME").unwrap_or_default();
    let root = if root.trim().is_empty() {
        home.join(".dsh")
    } else if root == "~" {
        home
    } else if let Some(rest) = root.strip_prefix("~/").or_else(|| root.strip_prefix("~\\")) {
        PathBuf::from(format!("{}/{rest}", home.to_str()?))
    } else {
        cwd.join(root)
    };
    let sessions = fs::canonicalize(root.join("sessions")).ok()?;
    let cwd = cwd.to_str()?;
    let dir = sessions.join(project_slug(cwd)).join(id);
    if fs::canonicalize(&dir).ok()? != dir {
        return None;
    }
    let compressed = dir.join("session.v4.jsonl.zstd");
    let raw = if compressed.exists() {
        let bytes = read_regular_bounded_nofollow(&compressed)?;
        let mut decoder = zstd::Decoder::with_buffer(bytes.as_slice()).ok()?;
        decoder.window_log_max(26).ok()?;
        bounded(decoder)?
    } else {
        read_regular_bounded_nofollow(&dir.join("session.v4.jsonl"))?
    };
    deepseek_context(&raw, id, cwd).ok().flatten()
}

#[derive(serde::Deserialize)]
struct LogRow {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    version: Value,
    #[serde(default)]
    id: Value,
    #[serde(default)]
    cwd: Value,
    #[serde(default, deserialize_with = "log_data")]
    data: Option<LogData>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LogData {
    #[serde(skip)]
    invalid: bool,
    context_window: Value,
    model: Value,
    provider: Value,
    usage: Value,
}

// Only context and usage rows require an object in the data field.
fn log_data<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<LogData>, D::Error> {
    use serde::{
        Deserialize,
        de::{IgnoredAny, MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer},
    };
    struct Data;
    impl<'de> Visitor<'de> for Data {
        type Value = Option<LogData>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("session data")
        }
        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            LogData::deserialize(MapAccessDeserializer::new(map)).map(Some)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(Some(LogData::invalid()))
        }
        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(Some(LogData::invalid()))
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(Some(LogData::invalid()))
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(Some(LogData::invalid()))
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(Some(LogData::invalid()))
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(Some(LogData::invalid()))
        }
    }
    de.deserialize_any(Data)
}

impl LogData {
    fn invalid() -> Self {
        Self {
            invalid: true,
            ..Default::default()
        }
    }
}

pub(crate) fn deepseek_context(
    log: &[u8],
    id: &str,
    cwd: &str,
) -> serde_json::Result<Option<Context>> {
    use serde::de::Error;
    let number = |v: &Value| {
        if v.is_null() {
            Ok(None)
        } else {
            v.as_u64()
                .map(Some)
                .ok_or_else(|| serde_json::Error::custom("Expected an unsigned integer"))
        }
    };
    let mut rows = serde_json::Deserializer::from_slice(log).into_iter::<LogRow>();
    let Some(header) = rows.next().transpose()? else {
        return Ok(None);
    };
    if header.kind.as_deref() != Some("session")
        || header.version.as_u64() != Some(4)
        || header.id != id
        || header.cwd != cwd
    {
        return Ok(None);
    }
    let mut c = Context {
        session: id.into(),
        ..Default::default()
    };
    let mut window = 0;
    for row in rows {
        let row = row?;
        let Some(data) = row.data else { continue };
        let kind = row.kind.as_deref();
        if data.invalid
            && matches!(
                kind,
                Some("request/context" | "assistant/message" | "compaction/summary")
            )
        {
            return Err(serde_json::Error::custom("Expected a data object"));
        }
        match kind {
            Some("request/context") => {
                window = number(&data.context_window)?.unwrap_or_default();
                if !(data.model.is_null() || data.model.is_string())
                    || window == 0 && !(data.provider.is_null() || data.provider.is_string())
                {
                    return Err(serde_json::Error::custom(
                        "Expected a model or provider name",
                    ));
                }
                if window == 0
                    && data.provider == "deepseek-official"
                    && matches!(
                        data.model.as_str(),
                        Some("deepseek-flash" | "deepseek-v4-pro")
                    )
                {
                    window = 1048576
                }
            }
            Some("assistant/message" | "compaction/summary") => {
                let usage = data.usage;
                if !usage.is_null() && !usage.is_object() {
                    return Err(serde_json::Error::custom("Expected a usage object"));
                }
                let Some(input) = number(&usage["inputTokens"])? else {
                    continue;
                };
                let used = input
                    .saturating_add(number(&usage["cacheReadTokens"])?.unwrap_or_default())
                    .saturating_add(number(&usage["cacheWriteTokens"])?.unwrap_or_default());
                let total = number(&usage["totalTokens"])?.unwrap_or(
                    used.saturating_add(number(&usage["outputTokens"])?.unwrap_or_default()),
                );
                c.tokens = Some(c.tokens.unwrap_or_default().saturating_add(total));
                c.used = used;
                c.size = window;
            }
            _ => {}
        }
    }
    Ok(c.tokens.is_some().then_some(c))
}

pub(crate) fn read_deepseek(g: &mut Stage, seat: Seat) {
    let Some(i) = g.find(seat.thread) else { return };
    let m = seat.member();
    let t = &mut g.threads[i];
    let id = t.session(m.agent, m.account);
    let old = t.context(m);
    let mut c = deepseek_log(&t.folder, id).unwrap_or_else(|| Context {
        session: id.into(),
        ..Default::default()
    });
    c.member = m.key();
    c.earlier = if old.session == id {
        old.earlier
    } else {
        old.tokens.unwrap_or(old.earlier)
    };
    c.tokens = c.tokens.map(|n| c.earlier.saturating_add(n));
    t.contexts.retain(|item| item.member != m.key());
    t.contexts.push(c);
}
