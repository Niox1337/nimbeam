/// The first line of the trimmed text, cut at a character boundary.
pub fn headline(text: &str, most: usize) -> String {
    let line = text.trim().split('\n').next().unwrap_or_default();
    if line.len() <= most {
        return line.into();
    }
    format!("{}…", &line[..line.floor_char_boundary(most)])
}

pub fn position(text: &str, what: &str, from: usize) -> Option<usize> {
    if from > text.len() {
        return None;
    }
    if what.is_empty() {
        return Some(from);
    }
    let start = text.ceil_char_boundary(from);
    text.get(start..)?.find(what).map(|i| start + i)
}

pub fn push_base64(out: &mut String, data: &[u8]) {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(data.len().div_ceil(3) * 4);
    for part in data.chunks(3) {
        let mut bytes = [0; 4];
        bytes[1..=part.len()].copy_from_slice(part);
        let n = u32::from_be_bytes(bytes);
        for i in 0..4 {
            out.push(if i > part.len() {
                '='
            } else {
                TABLE[(n >> (18 - 6 * i) & 63) as usize] as char
            })
        }
    }
}

pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A new secret for programs that talk to each other on one computer.
pub fn random_key() -> std::io::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn text_at<'a>(v: &'a serde_json::Value, key: &str) -> &'a str {
    v.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
}
