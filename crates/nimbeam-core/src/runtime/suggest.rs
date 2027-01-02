use super::{
    process::Wake,
    title::{Aside, lowest},
};
use crate::*;

const SUGGEST_NS: u64 = 60_000_000_000;

/// The most of a prompt and of a reply that the agent reads.
const READ_BYTES: usize = 2000;

/// What the user may want to say next in a thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub text: String,
    /// How many entries the thread had.
    pub entries: u64,
}

/// The most runs at the same time.
const RUNS: usize = 3;

/// The end of a reply in which a question to the user is looked for.
const END_BYTES: usize = 600;

/// What the agents are asked for once a turn has ended.
#[derive(Clone, Copy, Default)]
pub struct Wanted<'a> {
    /// The open threads, which get a suggestion.
    pub open: &'a [u64],
    pub suggest: bool,
    /// Whether to find out if a reply asks the user something.
    pub questions: bool,
}

/// A run that writes a suggestion or tells whether the last reply waits for an answer.
pub struct Suggesting {
    turn: Turn,
    run: Aside,
}

/// The turn a run is about and what the run is for.
struct Turn {
    thread: u64,
    entries: u64,
    suggests: bool,
    judges: bool,
}

impl Suggesting {
    pub fn judges(&self, thread: u64) -> bool {
        self.turn.judges && self.turn.thread == thread
    }
}

impl Stage {
    /// The suggested next prompt, as long as nothing has happened since the turn it follows.
    pub fn suggestion(&self, thread: u64) -> Option<&str> {
        let found = self.suggestions.get(&thread)?;
        self.awaits_prompt(thread, found.entries)
            .then_some(&found.text)
    }

    fn awaits_prompt(&self, thread: u64, entries: u64) -> bool {
        self.find(thread).is_some_and(|i| {
            let t = &self.threads[i];
            t.entry_count() == entries
                && t.phase == Phase::Idle
                && t.queue.is_empty()
                && !self.busy(thread)
        })
    }
}

/// Whether the end of a text holds a question mark that closes a sentence outside of code.
fn may_ask(reply: &str) -> bool {
    let mut fenced = false;
    let mut words = String::new();
    for line in reply.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced
        } else if !fenced {
            words.push_str(line);
            words.push('\n')
        }
    }
    let words = words.trim_end();
    let end = &words[words.ceil_char_boundary(words.len().saturating_sub(END_BYTES))..];
    end.match_indices(['?', '？']).any(|(at, mark)| {
        let next = end[at + mark.len()..].chars().next();
        mark == "？" || next.is_none_or(|c| c.is_whitespace() || "*_)\"'”’」』".contains(c))
    })
}

impl Thread {
    /// The prompt and the last reply of the last turn.
    fn last_turn(&self) -> Option<(&str, &str)> {
        let is_prompt = |e: &Entry| e.kind == EntryKind::Prompt;
        let start = self.entries.iter().rposition(is_prompt)?;
        let mut turn = self.entries[start + 1..].iter();
        let reply = turn.rfind(|e| e.kind == EntryKind::Reply && !e.child)?;
        Some((&self.entries[start].text, &reply.text))
    }

    pub(crate) fn may_ask(&self) -> bool {
        self.last_turn().is_some_and(|(_, reply)| may_ask(reply))
    }
}

const ASKS: &str =
    "the assistant ends with a question it needs answered to go on, not just an offer to do more";

fn request(t: &Thread, suggests: bool, judges: bool) -> Option<String> {
    let (asked, reply) = t.last_turn()?;
    let reply = &reply[reply.ceil_char_boundary(reply.len().saturating_sub(READ_BYTES))..];
    if !suggests {
        return Some(format!(
            "Reply with ? if {ASKS}. Otherwise reply with -. Use no tools.\n\nAssistant: {reply}"
        ));
    }
    let asked = &asked[..asked.floor_char_boundary(READ_BYTES)];
    let first = if judges {
        format!(" Put ? before it if {ASKS}.")
    } else {
        String::new()
    };
    Some(format!(
        "Write the message the user will most likely send next in this chat, in the language of the user, in at most 10 words. Use no tools. Reply with the message only, or with - if nothing is left to do.{first}\n\nUser: {asked}\n\nAssistant: {reply}"
    ))
}

fn clean(reply: &str) -> Option<String> {
    let line = reply.trim().lines().next()?;
    let line = line.trim_matches(|c: char| c.is_whitespace() || "\"“”「」".contains(c));
    let fits = line.chars().any(char::is_alphanumeric) && line.chars().count() <= 120;
    fits.then(|| line.into())
}

/// Splits the sign for a question from a reply.
fn judged(reply: &str) -> (bool, &str) {
    let reply = reply.trim_start_matches(|c: char| c.is_whitespace() || "\"`".contains(c));
    let rest = reply.strip_prefix(['?', '？']);
    (rest.is_some(), rest.unwrap_or(reply))
}

impl Turn {
    /// Takes in the reply of the run.
    fn take_in(&self, g: &mut Stage, reply: &str) {
        let (asks, text) = if self.judges {
            judged(reply)
        } else {
            (false, reply)
        };
        let (thread, entries) = (self.thread, self.entries);
        if let Some(text) = clean(text).filter(|_| self.suggests) {
            g.suggestions.insert(thread, Suggestion { text, entries });
        }
        if asks
            && g.awaits_prompt(thread, entries)
            && let Some(i) = g.find(thread)
        {
            g.threads[i].inbox.asks = true;
            g.saves.push(thread);
            g.news.push((thread, News::Asks))
        }
    }
}

/// Lets agents suggest the next prompt of the open threads once a turn has ended, and tell whether
/// a reply waits for an answer of the user. Returns the next deadline.
pub fn suggest(
    g: &mut Stage,
    running: &mut Vec<Suggesting>,
    wanted: Wanted<'_>,
    offers: &[Models],
    now_ns: u64,
    wake: &Wake,
) -> Option<u64> {
    let ended = |r: &mut Suggesting| {
        r.run.over(now_ns, wake) || !g.awaits_prompt(r.turn.thread, r.turn.entries)
    };
    for r in running.extract_if(.., ended).collect::<Vec<_>>() {
        if let Some(reply) = r.run.end(g, now_ns, wake) {
            r.turn.take_in(g, &reply)
        }
        wake.request()
    }
    if !wanted.questions {
        g.unjudged.clear()
    }
    let open = wanted.open.iter().filter(|_| wanted.suggest);
    let mut next: Vec<u64> = open
        .copied()
        .filter(|id| g.unsuggested.contains(id))
        .collect();
    next.extend(
        g.unjudged
            .iter()
            .filter(|id| !next.contains(id))
            .copied()
            .collect::<Vec<_>>(),
    );
    let waited = g.usage.deepseek.wanted;
    for id in next {
        if running.len() >= RUNS {
            break;
        }
        let Some(i) = g.find(id) else {
            g.unjudged.retain(|other| *other != id);
            continue;
        };
        if g.busy(id) {
            continue;
        }
        if g.threads[i].conductor == Agent::DeepSeek && !g.usage.deepseek.available() {
            continue;
        }
        let judges = g.unjudged.contains(&id);
        g.unjudged.retain(|other| *other != id);
        let suggests = wanted.suggest && g.unsuggested.remove(&id);
        let entries = g.threads[i].entry_count();
        if g.awaits_prompt(id, entries)
            && let Some(prompt) = request(&g.threads[i], suggests, judges)
        {
            let until = now_ns.saturating_add(SUGGEST_NS);
            let effort = lowest(offers, &g.threads[i]);
            let run = Aside::begin(g, i, prompt, effort, until, wake);
            let turn = Turn {
                thread: id,
                entries,
                suggests,
                judges,
            };
            running.extend(run.map(|run| Suggesting { turn, run }))
        }
    }
    if !waited && g.usage.deepseek.wanted {
        wake.request()
    }
    running.iter().map(|r| r.run.until).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suggestion_goes_when_the_thread_goes_on() {
        let mut g = Stage::default();
        let mut t = Thread::new(1, "Fix", Setup::default());
        t.push(EntryKind::Prompt, Agent::Codex, "Fix it");
        assert!(request(&t, true, false).is_none());
        let long = format!("{}Shall I run the tests?", "é".repeat(READ_BYTES));
        t.push(EntryKind::Reply, Agent::Codex, &long);
        assert!(request(&t, true, true).is_some_and(|r| r.ends_with("Shall I run the tests?")));
        g.restore(t);
        let seat = Seat {
            thread: 1,
            part: None,
            agent: Agent::Codex,
            account: 0,
        };
        g.live.push(seat);
        g.ended(seat, Outcome::Done);
        assert!(g.unsuggested.contains(&1) && g.unjudged == [1]);
        let text = clean("\n\"Yes, run `make test`\"\nMore").unwrap_or_default();
        assert_eq!(text, "Yes, run `make test`");
        assert!(clean("-").is_none() && clean("").is_none());
        g.suggestions.insert(1, Suggestion { text, entries: 2 });
        assert_eq!(g.suggestion(1), Some("Yes, run `make test`"));
        g.threads[0].push(EntryKind::Prompt, Agent::Codex, "Something else");
        assert_eq!(g.suggestion(1), None);
    }

    #[test]
    fn a_question_in_words_waits_until_the_next_prompt() {
        assert!(may_ask("Done.\n\n要用 A 还是 B？\n- A 更快\n- B 更省"));
        assert!(may_ask("**Which one should I keep?**"));
        assert!(!may_ask("See https://a.b/c?d=1 and `a?.b`"));
        assert!(!may_ask("Done.\n```\nwhere? \n```"));
        assert!(!may_ask(&format!("Why? {}", "x".repeat(END_BYTES))));
        let mut g = Stage::default();
        let mut t = Thread::new(1, "Fix", Setup::default());
        t.push(EntryKind::Prompt, Agent::Codex, "Fix it");
        t.push(EntryKind::Reply, Agent::Codex, "A or B?");
        g.restore(t);
        let turn = Turn {
            thread: 1,
            entries: 2,
            suggests: true,
            judges: true,
        };
        turn.take_in(&mut g, "- ");
        assert!(!g.threads[0].inbox.asks);
        g.threads[0].drop_entries();
        turn.take_in(&mut g, "? Use B");
        assert!(g.threads[0].inbox.asks);
        assert_eq!(g.suggestion(1), Some("Use B"));
        assert_eq!(g.news, [(1, News::Asks)]);
        prompted(&mut g, 0, true);
        assert!(!g.threads[0].inbox.asks);
    }
}
