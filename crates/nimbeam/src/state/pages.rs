use super::*;
#[derive(Default)]
pub struct PageEntry {
    pub rev: u64,
    pub urls: Vec<String>,
}
#[derive(Default)]
pub struct Pages {
    pub start: usize,
    pub entries: Vec<PageEntry>,
    pub urls: Vec<String>,
    pub open: bool,
}
pub fn local_pages(text: &str) -> Vec<String> {
    web_addresses(text)
        .into_iter()
        .rev()
        .filter_map(|a| {
            let url = text.get(a.start..a.end)?;
            let host = web_host(url)?;
            let (scheme, rest) = url.split_once("://")?;
            if rest.split(['/', '?', '#']).next()?.contains('@') {
                return None;
            }
            if host == "0.0.0.0" {
                let page = format!("{scheme}://localhost{}", rest.strip_prefix(host)?);
                return web(&page).then_some(page);
            }
            (host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]")
                .then(|| url.into())
        })
        .collect()
}
pub fn index_pages(pages: &mut Pages, t: &Thread, tools: &HashMap<u64, ToolLog>) {
    let mut seen = pages.start + pages.entries.len();
    if seen > t.entries.len() {
        *pages = Pages::default();
        seen = 0
    }
    if let Some(k) = t.entries[seen..]
        .iter()
        .rposition(|e| e.kind == EntryKind::Prompt)
    {
        *pages = Pages {
            start: seen + k + 1,
            ..Default::default()
        }
    }
    let mut changed = false;
    for (i, e) in t.entries.iter().skip(pages.start).enumerate() {
        if pages.entries.get(i).is_some_and(|row| row.rev == e.rev) {
            continue;
        }
        let urls = match e.kind {
            EntryKind::Reply => local_pages(&e.text),
            EntryKind::Step => tools
                .get(&t.id)
                .and_then(|log| log.details.get(&(pages.start + i)))
                .map(|call| local_pages(&call.output))
                .unwrap_or_default(),
            _ => vec![],
        };
        let row = PageEntry { rev: e.rev, urls };
        if let Some(old) = pages.entries.get_mut(i) {
            changed |= old.urls != row.urls;
            *old = row
        } else {
            changed |= !row.urls.is_empty();
            pages.entries.push(row)
        }
    }
    if !changed {
        return;
    }
    let mut unique = HashSet::new();
    pages.urls = pages
        .entries
        .iter()
        .rev()
        .flat_map(|e| &e.urls)
        .filter(|url| unique.insert(*url))
        .take(8)
        .cloned()
        .collect();
    if pages.urls.len() < 2 {
        pages.open = false
    }
}
pub fn pages_button(pages: &Pages) -> Option<(String, Read)> {
    let url = pages.urls.first()?;
    Some(if pages.urls.len() == 1 {
        (
            t!("Open {name}", name = url),
            Read::Open(Destination::Link(url.clone())),
        )
    } else {
        (t!("Choose page · {url}", url), Read::Pages)
    })
}
pub fn pages_menu(pages: &Pages) -> impl Iterator<Item = (String, Read)> + '_ {
    pages.urls.iter().map(|url| {
        (
            t!("Open {name}", name = url),
            Read::Open(Destination::Link(url.clone())),
        )
    })
}
