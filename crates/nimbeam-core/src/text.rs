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

pub(crate) fn text_at<'a>(v: &'a serde_json::Value, key: &str) -> &'a str {
    v.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
}
