use super::{
    player::{listen, rest, start},
    process::Wake,
};
use crate::*;

const TITLE_NS: u64 = 60_000_000_000;

/// A short run of the agent of a thread that writes the title of the thread.
pub struct Titling {
    thread: u64,
    /// The title the thread had when the run began.
    title: String,
    stage: Stage,
    player: Player,
    until: u64,
}

impl Thread {
    /// Whether the title is still the start of the first prompt.
    fn untitled(&self) -> bool {
        let first = self.entries.iter().find(|e| e.kind == EntryKind::Prompt);
        self.cues.is_empty() && first.is_some_and(|e| self.title == headline(&e.text, 60))
    }
}

fn request(t: &Thread) -> Option<String> {
    let start = t.entries.iter().position(|e| e.kind == EntryKind::Prompt)?;
    let turn = t.entries[start + 1..].iter();
    let reply = turn
        .take_while(|e| e.kind != EntryKind::Prompt)
        .filter(|e| e.kind == EntryKind::Reply)
        .last()?;
    let cut = |text: &str| text[..text.floor_char_boundary(2000)].to_owned();
    Some(format!(
        "Title this chat in at most 6 words, in the language of the user. Use no tools. Reply with the title only.\n\nUser: {}\n\nAssistant: {}",
        cut(&t.entries[start].text),
        cut(&reply.text)
    ))
}

fn clean(reply: &str) -> String {
    let line = reply.trim().lines().next().unwrap_or_default();
    let line = line.trim_matches(|c: char| c.is_whitespace() || "\"'`*#“”「」《》.。".contains(c));
    headline(line, 80)
}

const EFFORTS: [&str; 9] = [
    "none", "off", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// The lowest effort that the model of the thread offers.
fn lowest(offers: &[Models], t: &Thread) -> String {
    let offer = offers.iter().find(|o| o.agent == t.conductor);
    let levels = offer.map(|o| o.levels(&t.model)).unwrap_or_default();
    if levels.is_empty() && matches!(t.conductor, Agent::Claude | Agent::Codex) {
        return "low".into();
    }
    let mut known = EFFORTS.iter();
    let found = known.find(|e| levels.iter().any(|l| l.id == **e));
    found.map(ToString::to_string).unwrap_or_default()
}

fn begin(g: &mut Stage, i: usize, offers: &[Models], now_ns: u64, wake: &Wake) -> Option<Titling> {
    let t = &g.threads[i];
    let prompt = request(t)?;
    let job = Job {
        seat: Seat {
            thread: t.id,
            part: None,
            agent: t.conductor,
            account: t.account,
        },
        prompt,
        folder: t.folder.clone(),
        mode: Mode::ReadOnly,
        model: t.model.clone(),
        effort: lowest(offers, t),
        titling: true,
        ..Default::default()
    };
    let (thread, title) = (t.id, t.title.clone());
    let mut stage = Stage::default();
    stage.threads.push(Thread::new(thread, "", t.setup()));
    let player = start(job, &g.usage.deepseek, &mut g.resting, wake).ok()?;
    Some(Titling {
        thread,
        title,
        stage,
        player,
        until: now_ns.saturating_add(TITLE_NS),
    })
}

/// Lets agents title the threads whose first turn has ended. Returns the next deadline.
pub fn write_titles(
    g: &mut Stage,
    running: &mut Vec<Titling>,
    offers: &[Models],
    now_ns: u64,
    wake: &Wake,
) -> Option<u64> {
    for id in std::mem::take(&mut g.untitled) {
        let Some(i) = g.find(id).filter(|&i| g.threads[i].untitled()) else {
            continue;
        };
        if g.threads[i].conductor == Agent::DeepSeek && !g.usage.deepseek.available() {
            g.untitled.push(id);
            wake.request();
        } else {
            running.extend(begin(g, i, offers, now_ns, wake))
        }
    }
    let over = running.extract_if(.., |r| {
        let p = &mut r.player;
        let ended = listen(p, &mut r.stage, now_ns, wake) || p.finished || p.context_until > 0;
        ended || p.failed || !r.stage.questions.is_empty() || now_ns >= r.until
    });
    for mut r in over.collect::<Vec<_>>() {
        let own = &mut r.stage.threads[0];
        own.close_reply();
        let reply = own.entries.iter().rfind(|e| e.kind == EntryKind::Reply);
        let title = reply.map(|e| clean(&e.text)).unwrap_or_default();
        if !r.player.failed
            && !title.is_empty()
            && let Some(i) = g.find(r.thread)
            && g.threads[i].title == r.title
        {
            g.threads[i].title = title;
            g.saves.push(r.thread)
        }
        rest(r.player, &mut g.resting, now_ns, wake)
    }
    g.resting.retain_mut(|r| r.stay(now_ns, wake));
    let rests = g.resting.iter().map(|r| r.until);
    running.iter().map(|r| r.until).chain(rests).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_title_nobody_chose_is_replaced() {
        let mut t = Thread::new(1, headline("Fix the parser", 60), Setup::default());
        t.push(EntryKind::Prompt, Agent::Claude, "Fix the parser");
        assert!(t.untitled() && request(&t).is_none());
        t.push(EntryKind::Reply, Agent::Claude, "Done");
        assert!(request(&t).is_some_and(|r| r.ends_with("Assistant: Done")));
        t.title = "Mine".into();
        assert!(!t.untitled());
        let offer = |ids: &[&str]| Models {
            efforts: ids.iter().map(|id| named(id, "")).collect(),
            ..Default::default()
        };
        assert_eq!(lowest(&[offer(&["high", "minimal", "low"])], &t), "minimal");
        assert_eq!(lowest(&[], &t), "low");
        assert_eq!(clean("\n**\"Parser repair\"**\nMore"), "Parser repair");
    }
}
