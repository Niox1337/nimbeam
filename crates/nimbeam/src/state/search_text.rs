use super::*;
pub fn plain_reply(text: &str) -> String {
    let body = text.replace("**", "").replace('`', "");
    if !body.contains("](") {
        return body;
    }
    let mut out = String::new();
    let mut from = 0;
    for a in addresses(&body, true) {
        if a.start == a.label {
            continue;
        }
        out.push_str(&body[from..a.start]);
        out.push_str(&body[a.label..a.to]);
        from = a.end
    }
    out.push_str(&body[from..]);
    out
}
pub fn folded_text(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars()
        .map(|c| match c {
            'İ' | 'ı' => c,
            'ſ' => 's',
            'ς' => 'σ',
            'µ' => 'μ',
            'ϐ' => 'β',
            'ϑ' => 'θ',
            'ϕ' => 'φ',
            'ϖ' => 'π',
            'ϰ' => 'κ',
            'ϱ' => 'ρ',
            'ϵ' => 'ε',
            'ι' | '\u{345}' => 'ι',
            _ => c.to_lowercase().next().unwrap_or(c),
        })
        .collect()
}
pub fn match_at(text: &str, query: &str) -> Option<usize> {
    if query.is_empty() {
        return Some(0);
    }
    if text.is_ascii() {
        return text.to_ascii_lowercase().find(query);
    }
    let folded = folded_text(text);
    original_offset(text, &folded, folded.find(query)?)
}
pub fn original_offset(text: &str, folded: &str, at: usize) -> Option<usize> {
    if at == 0 || text.is_ascii() {
        return Some(at);
    }
    text.char_indices()
        .nth(folded.get(..at)?.chars().count())
        .map(|(pos, _)| pos)
}
pub fn match_end(text: &str, at: usize, query: &str) -> usize {
    text.get(at..)
        .and_then(|s| s.char_indices().nth(query.chars().count()))
        .map_or(text.len(), |(pos, _)| at + pos)
}
pub fn excerpt(text: &str, at: usize, query: &str) -> Option<(String, Match)> {
    let stop = match_end(text, at, query);
    let mut start = at.saturating_sub(36);
    let mut end = text.len().min(stop + 48);
    // Chinese and similar text has no spaces and can be cut between any two characters.
    let apart = |c: char| c.is_whitespace() || c >= '\u{2e80}';
    let cut = |i: usize| {
        text.is_char_boundary(i) && (text[..i].ends_with(apart) || text[i..].starts_with(apart))
    };
    while start > 0 && start < at && !cut(start) {
        start += 1
    }
    while end < text.len() && end > stop && !cut(end) {
        end -= 1
    }
    let line = plain_reply(text.get(start..end)?).replace("~~", "");
    let mut parts = vec![];
    for raw in line.lines() {
        let mut part = raw.trim();
        if is_rule(part) {
            continue;
        }
        part = part.get(mark_len(part)..)?.trim();
        while part.starts_with(['#', '>']) {
            part = part.get(1..)?.trim()
        }
        if part.is_empty() {
            continue;
        }
        let mut part = part.trim_matches(['|', ' ']).to_string();
        for mark in ["__", "*", "_"] {
            if query.contains(mark) || part.matches(mark).take(2).count() < 2 {
                continue;
            }
            part = part
                .trim_start_matches(mark)
                .trim_end_matches(mark)
                .replace(&format!(" {mark}"), " ")
                .replace(&format!("{mark} "), " ")
        }
        parts.push(part)
    }
    let mut out = if start > 0 {
        String::from("… ")
    } else {
        String::new()
    };
    out.push_str(&parts.join(" "));
    if end < text.len() {
        out.push_str(" …")
    }
    let pos = match_at(&out, query)?;
    let found = Match {
        start: pos,
        end: match_end(&out, pos, query),
        rank: 0,
    };
    Some((out, found))
}
pub fn is_rule(line: &str) -> bool {
    line.contains("---")
        && line
            .chars()
            .all(|c| c.is_whitespace() || matches!(c, '-' | '|' | ':'))
}
pub fn mark_len(line: &str) -> usize {
    if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ") {
        return 1;
    }
    let n = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..4).contains(&n) && line[n..].starts_with(". ") {
        n + 1
    } else {
        0
    }
}
