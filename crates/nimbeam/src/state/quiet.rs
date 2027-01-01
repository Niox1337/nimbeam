use super::*;
use std::collections::HashSet;

/// The minutes of silence after which a context can be compacted.
pub const QUIET_CHOICES: [u64; 4] = [5, 15, 30, 60];
/// The minutes that work nobody watches can be limited to.
pub const LIMIT_CHOICES: [u64; 4] = [30, 60, 120, 240];
/// The context that is worth compacting while its size is not known.
const FULL_TOKENS: u64 = 100_000;

#[derive(Default)]
pub struct Quiet {
    /// When the last turn of each thread ended.
    since_ms: HashMap<u64, u64>,
    /// The threads that are compacted without an order of the user.
    compacting: HashSet<u64>,
}

/// Notes the turns that have just ended and takes back the news of automatic compactions.
pub fn note_quiet(s: &mut State) {
    let (stage, quiet) = (&mut s.stage, &mut s.quiet);
    let ended = |news| matches!(news, News::Finished | News::Failed);
    stage
        .news
        .retain(|&(id, news)| !(ended(news) && quiet.compacting.contains(&id)));
    let running = &stage.usage.compacting;
    let runs = |id: &u64| running.iter().any(|seat| seat.thread == *id);
    quiet.compacting.retain(runs);
    if s.settings.prefs.compact_after == 0 {
        return quiet.since_ms.clear();
    }
    for &(id, news) in &stage.news {
        if news == News::Finished {
            quiet.since_ms.insert(id, s.now_ms);
        }
    }
}

/// Whether the context of a thread is at least half full and nothing of the thread waits.
fn worth_compacting(s: &State, i: usize) -> bool {
    let t = &s.stage.threads[i];
    let context = t.context(t.lead());
    let full = if context.size > 0 {
        context.used.saturating_mul(2) >= context.size
    } else {
        context.used >= FULL_TOKENS
    };
    let compacted = |e: &nimbeam_core::Entry| e.text == nimbeam_core::COMPACTED;
    full && t.queue.is_empty()
        && !t.entries.last().is_some_and(compacted)
        && host_of(&t.folder).is_none_or(|host| is_connected(&host))
}

/// Compacts the contexts of threads that have been silent for long enough.
pub fn compact_quiet(s: &mut State, dir: &str, now_ns: u64) {
    let wait = s.settings.prefs.compact_after.saturating_mul(60_000);
    let threads: Vec<_> = s.quiet.since_ms.iter().map(|(&id, &at)| (id, at)).collect();
    for (id, since) in threads {
        let Some(i) = s.stage.find(id).filter(|_| !s.stage.busy(id)) else {
            s.quiet.since_ms.remove(&id);
            continue;
        };
        let left = since.saturating_add(wait).saturating_sub(s.now_ms);
        if left > 0 {
            deadline(&mut s.cue.due_ns, now_ns, left);
            continue;
        }
        if s.current == Some(id) && s.composer.has_prompt() {
            deadline(&mut s.cue.due_ns, now_ns, 60_000);
            continue;
        }
        s.quiet.since_ms.remove(&id);
        if s.stage.threads[i].away.is_some() && !ensure_entries(s, dir, i)
            || !worth_compacting(s, i)
        {
            continue;
        }
        let setup = s.stage.threads[i].setup();
        s.stage.compact(i, &setup);
        if s.stage.busy(id) {
            s.quiet.compacting.insert(id);
            s.cue.due_ns = 1
        }
    }
}

pub fn limit_ns(minutes: u64) -> u64 {
    minutes.saturating_mul(60_000_000_000)
}

#[cfg(test)]
mod tests {
    use super::super::test_helper::*;
    use super::*;

    #[test]
    fn a_silent_thread_is_compacted_once_and_without_news() -> Result {
        let temp = TempDir::new()?;
        let dir = &temp.timeline();
        let mut s = sample();
        let m = s.setup.lead();
        s.stage.available = vec![m];
        s.settings.prefs.compact_after = 5;
        let t = &mut s.stage.threads[0];
        let id = t.id;
        t.remember(m.agent, "session", m.account);
        t.contexts = vec![nimbeam_core::Context {
            member: m.key(),
            used: 60,
            size: 100,
            ..Default::default()
        }];
        s.stage.news.push((id, News::Finished));
        note_quiet(&mut s);
        assert_eq!(take(&mut s.stage.news), [(id, News::Finished)]);
        s.now_ms += 299_000;
        compact_quiet(&mut s, dir, 1);
        assert!(!s.stage.busy(id) && s.cue.due_ns > 1);
        s.now_ms += 1_000;
        compact_quiet(&mut s, dir, 1);
        let job = s.stage.jobs.pop().expect("a compaction");
        assert!(job.compact);
        s.stage.ended(job.seat, Outcome::Done);
        note_quiet(&mut s);
        assert!(s.stage.news.is_empty());
        s.now_ms += 600_000;
        compact_quiet(&mut s, dir, 1);
        assert!(!s.stage.busy(id));
        Ok(())
    }
}
