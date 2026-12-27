use super::*;
pub fn scan_prompts(t: &Thread, query: &str, cancelled: impl Fn() -> bool) -> Vec<Hit> {
    let mut hits = vec![];
    for (i, e) in t.entries.iter().enumerate().rev() {
        if cancelled() {
            break;
        }
        if e.kind != EntryKind::Prompt {
            continue;
        }
        let text = &e.text;
        let mut start = 0;
        loop {
            if cancelled() {
                return vec![];
            }
            let next = text.floor_char_boundary(start + if query.is_empty() { 120 } else { 32768 });
            let end = text.floor_char_boundary(next.saturating_add(query.len().saturating_mul(4)));
            if let Some(pos) = match_at(&text[start..end], query) {
                let from = start + pos;
                let stop = match_end(text, from, query);
                let left = text.floor_char_boundary(from.saturating_sub(36));
                let right = text.floor_char_boundary(stop + 120);
                hits.push(Hit {
                    id: i as u64,
                    prompt: Some(t.id),
                    title: text[left..right].replace(['\r', '\n'], " "),
                    found: Match {
                        start: from - left,
                        end: stop - left,
                        rank: 0,
                    },
                    mark: "arrow.turn.down.right",
                    ..Default::default()
                });
                break;
            }
            if end == text.len() {
                break;
            }
            start = next
        }
    }
    hits
}
