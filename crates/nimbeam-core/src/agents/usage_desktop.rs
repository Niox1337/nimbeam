use crate::runtime::locate::{account_dir, home_dir};
use crate::*;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

/// The most bytes read of a cache entry and of the answer packed in it.
const ENTRY_BYTES: u64 = 512 * 1024;
const MAGIC: [u8; 8] = 0xfcfb_6d1b_a772_5c30u64.to_le_bytes();
/// The size of the header that comes before the key of a cache entry.
const HEADER: usize = 24;

#[derive(serde::Deserialize)]
struct Config {
    #[serde(rename = "oauthAccount")]
    account: Account,
}

#[derive(serde::Deserialize)]
struct Account {
    #[serde(rename = "organizationUuid")]
    id: String,
}

/// The saved resets of a Claude account, from the answer Claude Desktop keeps of its Usage page.
pub fn desktop_resets(m: Member, now_ms: u64) -> Option<Resets> {
    if m.agent != Agent::Claude {
        return None;
    }
    let dir = account_dir(m).or_else(|| std::env::var("CLAUDE_CONFIG_DIR").ok());
    let dir = dir.filter(|d| !d.is_empty()).or_else(home_dir)?;
    let text = fs::read(Path::new(&dir).join(".claude.json")).ok()?;
    let id = serde_json::from_slice::<Config>(&text).ok()?.account.id;
    let folders = cache_folders();
    folders
        .iter()
        .filter_map(|folder| cached_resets(folder, &id, now_ms / 1000))
        .max_by_key(|r| r.seen)
}

fn cache_folders() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    {
        if let Ok(dir) = std::env::var("APPDATA") {
            roots.push(Path::new(&dir).join("Claude"))
        }
        if let Ok(dir) = std::env::var("LOCALAPPDATA") {
            for (parent, name, inner) in [
                ("Claude-Data", "", ""),
                ("Packages", "Claude_", r"LocalCache\Roaming\Claude"),
            ] {
                let entries = fs::read_dir(Path::new(&dir).join(parent));
                for entry in entries.into_iter().flatten().flatten() {
                    if entry.file_name().to_string_lossy().starts_with(name) {
                        roots.push(entry.path().join(inner))
                    }
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    roots.extend(home_dir().map(|h| Path::new(&h).join("Library/Application Support/Claude")));
    #[cfg(not(any(windows, target_os = "macos")))]
    roots.extend(home_dir().map(|h| Path::new(&h).join(".config/Claude")));
    roots
        .iter()
        .map(|root| root.join("Cache").join("Cache_Data"))
        .collect()
}

/// The newest answer about the account with this id. The name of an entry follows from its key,
/// so no other entry is opened.
pub(crate) fn cached_resets(folder: &Path, id: &str, now: u64) -> Option<Resets> {
    if id.len() != 36 || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return None;
    }
    ["_dk_https://claude.ai https://claude.ai ", ""]
        .iter()
        .filter_map(|site| {
            let key = format!(
                "1/0/{site}https://claude.ai/api/organizations/{id}/usage?cedar_ember=1&skip_spend=1"
            );
            let mut bytes = Vec::new();
            let file = File::open(folder.join(entry_name(&key))).ok()?;
            file.take(ENTRY_BYTES).read_to_end(&mut bytes).ok()?;
            read_entry(&bytes, &key, now)
        })
        .max_by_key(|r| r.seen)
}

pub(crate) fn entry_name(key: &str) -> String {
    let hash = sha1(key.as_bytes());
    format!("{:08x}{:08x}_0", hash[1].swap_bytes(), hash[0].swap_bytes())
}

fn read_entry(bytes: &[u8], key: &str, now: u64) -> Option<Resets> {
    let body = bytes.get(HEADER..)?.strip_prefix(key.as_bytes())?;
    if !bytes.starts_with(&MAGIC) {
        return None;
    }
    let mut text = Vec::new();
    zstd::Decoder::with_buffer(body)
        .ok()?
        .single_frame()
        .take(ENTRY_BYTES)
        .read_to_end(&mut text)
        .ok()?;
    let answer: Value = serde_json::from_slice(&text).ok()?;
    let block = &answer["cedar_ember"];
    if !flag_at(block, "eligible") {
        return None;
    }
    let mut saved = Resets {
        seen: answer_time(body)? * 1000,
        ..Default::default()
    };
    for grant in rows(&block["grants"]) {
        let left = count_at(grant, "resets_left").unwrap_or_default();
        let starts = reset_time(text_at(grant, "starts_at"));
        let expires = reset_time(text_at(grant, "ends_at"));
        let now = now as i64;
        if left == 0 || flag_at(grant, "paused") || starts > now || expires > 0 && expires <= now {
            continue;
        }
        saved.count = saved.count.saturating_add(left);
        saved.list.push(Reset {
            id: text_at(grant, "id").into(),
            expires,
        })
    }
    saved
        .list
        .sort_by_key(|r| if r.expires > 0 { r.expires } else { i64::MAX });
    Some(saved)
}

/// The `date` header of an answer in seconds, such as `Tue, 29 Dec 2026 01:23:59 GMT`.
fn answer_time(bytes: &[u8]) -> Option<u64> {
    const NAME: &[u8] = b"\0date:";
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let at = bytes
        .windows(NAME.len())
        .rposition(|w| w.eq_ignore_ascii_case(NAME))?;
    let text = std::str::from_utf8(bytes.get(at + NAME.len()..)?.get(..30)?).ok()?;
    let mut parts = text.split([' ', '\0']).filter(|p| !p.is_empty()).skip(1);
    let (day, month, year, time) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let month = MONTHS.find(month)? / 3 + 1;
    let seconds = reset_time(&format!("{year}-{month:02}-{day}T{time}Z"));
    (seconds > 0).then_some(seconds as u64)
}

fn sha1(data: &[u8]) -> [u32; 5] {
    let mut h = [
        0x67452301u32,
        0xefcdab89,
        0x98badcfe,
        0x10325476,
        0xc3d2e1f0,
    ];
    let mut text = data.to_vec();
    text.push(0x80);
    text.resize((text.len() + 8).next_multiple_of(64) - 8, 0);
    text.extend((data.len() as u64 * 8).to_be_bytes());
    for block in text.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (word, bytes) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*bytes)
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1)
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => (b & c | !b & d, 0x5a827999),
                1 => (b ^ c ^ d, 0x6ed9eba1),
                2 => (b & c | b & d | c & d, 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6u32),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next)
        }
        for (old, new) in h.iter_mut().zip([a, b, c, d, e]) {
            *old = old.wrapping_add(new)
        }
    }
    h
}
