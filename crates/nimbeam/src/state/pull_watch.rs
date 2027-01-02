use super::*;
use nimbeam_core::{
    GitError, PullBranch, PullPhase, PullReport, PullWatch, below, look_up_pull, read_pull,
    repositories,
};
use nimbeam_locale::t;
use std::sync::mpsc::TryRecvError;

const FIRST_NS: u64 = 20_000_000_000;
const RUNNING_NS: u64 = 60_000_000_000;
const CALM_NS: u64 = 300_000_000_000;
const REFUSED_NS: u64 = 900_000_000_000;
/// How long failed checks wait for the ones that still run.
const PATIENCE_NS: u64 = 600_000_000_000;
/// How often failed checks of one pull request go back to the agent by themselves.
const ATTEMPTS: u8 = 3;

/// When each thread asks about its pull request again, and the threads that may have a new one.
#[derive(Default)]
pub struct PullWatches {
    due_ns: HashMap<u64, u64>,
    /// The thread and when to look, zero for at once.
    pub new: Vec<(u64, u64)>,
    /// The repositories in which the user created pull requests.
    pub created: HashMap<u64, String>,
    /// The threads whose agents get the failed checks, and when.
    pub fixes: HashMap<u64, u64>,
}

pub enum WatchReply {
    /// A thread, whether another look may follow and the branch.
    Found(u64, bool, Option<Box<PullBranch>>),
    Read(u64, String, u64, Result<PullReport, GitError>),
}

impl State {
    /// Watches an open pull request for one thread. A thread that watches it or this one if it
    /// watches another only gives that up when `take` is set.
    pub fn watch_pull(&mut self, id: u64, branch: &PullBranch, take: bool) {
        let Some(pull) = &branch.pull else { return };
        let open = matches!(pull.phase, PullPhase::Open | PullPhase::Draft);
        let Some(i) = self.stage.find(id).filter(|_| open) else {
            return;
        };
        let same = |t: &Thread| {
            let watch = t.pull.as_ref();
            watch.is_some_and(|w| w.is_same(&branch.repo, pull.number))
        };
        let threads = &mut self.stage.threads;
        let holder = threads.iter().position(same);
        if holder == Some(i) || !take && (holder.is_some() || threads[i].pull.is_some()) {
            return;
        }
        let watch = holder.and_then(|k| {
            self.stage.saves.push(threads[k].id);
            threads[k].pull.take()
        });
        threads[i].pull = Some(watch.unwrap_or_else(|| PullWatch {
            repo: branch.repo.clone(),
            number: pull.number,
            seen: written(self.now_ms),
            ..PullWatch::default()
        }));
        self.stage.saves.push(id);
        self.pull.watches.due_ns.remove(&id);
    }

    /// The pull request of the open thread when it has something to tell.
    pub fn pull_news(&self) -> Option<&PullWatch> {
        let watch = self.stage.threads[self.at()?].pull.as_ref();
        watch.filter(|w| !w.is_quiet())
    }
}

/// A time the way GitHub writes it.
fn written(ms: u64) -> String {
    let Some(t) = civil(ms, false) else {
        return String::new();
    };
    let (year, month) = (t.tm_year + 1900, t.tm_mon + 1);
    let (day, hour, minute, second) = (t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Notes the threads whose last turn mentions a pull request that is not watched.
pub fn note_pulls(s: &mut State) {
    let queued = std::mem::take(&mut s.stage.pulls);
    if !s.settings.prefs.notify_pulls {
        return;
    }
    let news = s.stage.news.iter();
    let ended = news.filter(|(_, news)| *news == News::Finished);
    let ended = ended.filter(|(id, _)| {
        let i = s.stage.find(*id);
        i.is_some_and(|i| s.stage.threads[i].names_new_pull())
    });
    for id in queued.into_iter().chain(ended.map(|(id, _)| *id)) {
        s.pull.watches.created.remove(&id);
        s.pull.watches.new.retain(|(known, _)| *known != id);
        s.pull.watches.new.push((id, 0))
    }
}

/// Watches the pull request of the branch of a thread. A thread that names it takes it over.
fn found(s: &mut State, id: u64, branch: &PullBranch) {
    let (Some(i), Some(pull)) = (s.stage.find(id), &branch.pull) else {
        return;
    };
    let own = format!("{}/pull/{}", branch.repo, pull.number);
    let mut entries = s.stage.threads[i].entries.iter();
    let take = entries.any(|e| e.text.contains(&own));
    s.watch_pull(id, branch, take)
}

fn heard(
    s: &mut State,
    id: u64,
    repo: &str,
    number: u64,
    report: Result<PullReport, GitError>,
    now: u64,
) {
    let Some(i) = s.stage.find(id) else { return };
    let t = &mut s.stage.threads[i];
    let Some(watch) = t.pull.as_mut().filter(|w| w.is_same(repo, number)) else {
        return;
    };
    let Ok(report) = report else {
        s.pull.watches.due_ns.insert(id, now + REFUSED_NS);
        return;
    };
    if !report.open {
        t.pull = None;
        s.stage.saves.push(id);
        return;
    }
    let wait = if report.running { RUNNING_NS } else { CALM_NS };
    s.pull.watches.due_ns.insert(id, now + wait);
    let before = watch.clone();
    let running = report.running;
    let (mut failed, commented) = watch.hear(report);
    let fixes = &mut s.pull.watches.fixes;
    if let Some(due) = fixes.get_mut(&id).filter(|_| !running) {
        *due = now
    }
    if *watch == before {
        return;
    }
    if failed
        && s.settings.prefs.fix_checks
        && watch.handed < ATTEMPTS
        && t.inbox.place == Place::Active
        && t.mode != Mode::ReadOnly
    {
        fixes.insert(id, if running { now + PATIENCE_NS } else { now });
        failed = false
    }
    let body = if failed {
        t!("Checks of pull request #{number} failed", number)
    } else {
        t!("New comments on pull request #{number}", number)
    };
    let title = t.title.clone();
    s.stage.saves.push(id);
    if !(failed || commented) || s.front && !s.in_settings && s.current == Some(id) {
        return;
    }
    if s.stage.threads[i].inbox.place != Place::Active {
        s.place(i, Place::Active)
    }
    s.remind(i, News::Unread);
    send_notice(&Note {
        thread: id,
        title,
        body,
    })
}

/// Sends failed checks to the agents of threads that are at rest.
pub fn fix_checks(s: &mut State, dir: &str, now: u64) {
    for (id, due) in s.pull.watches.fixes.clone() {
        let found = s.stage.find(id).filter(|_| s.settings.prefs.fix_checks);
        let failed = found.filter(|&i| {
            let t = &s.stage.threads[i];
            let watch = t.pull.as_ref();
            t.inbox.place == Place::Active && watch.is_some_and(|w| !w.checks.is_empty())
        });
        let Some(i) = failed else {
            s.pull.watches.fixes.remove(&id);
            continue;
        };
        let writes = s.current == Some(id) && s.composer.has_prompt();
        let rests = s.stage.threads[i].queue.is_empty()
            && news_for(s, id) != Some(News::Asks)
            && !s.stage.busy(id)
            && s.git.thread != Some(id)
            && !s.project.preparing(id)
            && !is_cut_off(&s.stage.threads[i].folder);
        if due > now || writes || !rests {
            deadline(&mut s.cue.due_ns, now, 30_000);
            continue;
        }
        s.pull.watches.fixes.remove(&id);
        let t = &mut s.stage.threads[i];
        let setup = t.setup();
        let Some(watch) = t.pull.as_mut() else {
            continue;
        };
        let before = watch.clone();
        let text = PullWatch {
            comments: vec![],
            ..before.clone()
        }
        .request();
        watch.checks.clear();
        watch.handed += 1;
        let cue = Cue {
            prompt: Prompt {
                text,
                ..Prompt::default()
            },
            setup,
            trigger: Trigger::Instant(s.now_ms),
            ..Cue::default()
        };
        if add_cue(s, dir, i, cue) {
            s.cue.due_ns = 1
        } else {
            s.stage.threads[i].pull = Some(before)
        }
    }
}

/// Asks about the watched pull requests one after another. Returns when to ask again.
pub fn watch_pulls(
    s: &mut State,
    job: &mut Option<Worker<WatchReply>>,
    notify: &Notify,
    path: Option<&str>,
    now: u64,
) -> Option<u64> {
    let on = s.settings.prefs.notify_pulls;
    if let Some(worker) = job {
        match worker.result() {
            Err(TryRecvError::Empty) => return None,
            _ if !on => {}
            Ok(WatchReply::Found(id, _, Some(branch))) => found(s, id, &branch),
            Ok(WatchReply::Read(id, repo, number, report)) => {
                heard(s, id, &repo, number, report, now)
            }
            Ok(WatchReply::Found(id, again, None)) => {
                let i = s.stage.find(id);
                if i.is_some_and(|i| is_cut_off(&s.stage.threads[i].folder)) {
                    s.pull.watches.new.push((id, 0))
                } else if again {
                    s.pull.watches.new.push((id, now + REFUSED_NS))
                }
            }
            Err(TryRecvError::Disconnected) => {}
        }
        *job = None
    }
    if !on {
        s.pull.watches.new.clear()
    }
    if !on || s.finding {
        return None;
    }
    let path = path.map(str::to_owned);
    let folder = |id| Some(&s.stage.threads[s.stage.find(id)?].folder);
    let new = &mut s.pull.watches.new;
    new.retain(|&(id, _)| folder(id).is_some());
    let ready =
        |&(id, at): &(u64, u64)| at <= now && folder(id).is_some_and(|folder| !is_cut_off(folder));
    if let Some(k) = new.iter().position(ready) {
        let (id, at) = new.remove(k);
        let created = s.pull.watches.created.get(&id);
        let folder = created.or(folder(id)).cloned().unwrap_or_default();
        let t = s.stage.find(id).map(|i| &s.stage.threads[i]);
        let told = t.iter().flat_map(|t| &t.entries).map(|e| &*e.text);
        let told: String = told.filter(|text| text.contains("/pull/")).collect();
        *job = Worker::start(notify, move || {
            let look = |folder: &str| look_up_pull(folder, path.as_deref());
            let found = look(&folder).or_else(|e| {
                let names = repositories(&folder).unwrap_or_default();
                let found = names.iter().filter_map(|n| look(&below(&folder, n)).ok());
                let named = |branch: &PullBranch| {
                    let pull = branch.pull.as_ref()?;
                    told.rfind(&format!("{}/pull/{}", branch.repo, pull.number))
                };
                let found = found.filter(|branch| branch.pull.is_some());
                found.max_by_key(named).ok_or(e)
            });
            WatchReply::Found(id, at == 0, found.ok().map(Box::new))
        })
        .ok();
        return None;
    }
    let due_ns = &mut s.pull.watches.due_ns;
    let later = new.iter().map(|(_, at)| *at);
    let mut next = later.filter(|at| *at > now).min();
    for t in &s.stage.threads {
        let Some(watch) = t.pull.as_ref().filter(|_| !is_cut_off(&t.folder)) else {
            continue;
        };
        let due = due_ns.entry(t.id).or_insert(now + FIRST_NS);
        if *due > now {
            next = Some(next.map_or(*due, |at: u64| at.min(*due)));
            continue;
        }
        *due = now + REFUSED_NS;
        let (id, folder) = (t.id, t.folder.clone());
        let (repo, number) = (watch.repo.clone(), watch.number);
        *job = Worker::start(notify, move || {
            let report = read_pull(&folder, &repo, number, path.as_deref());
            WatchReply::Read(id, repo, number, report)
        })
        .ok();
        return None;
    }
    next
}

#[cfg(test)]
mod tests {
    use super::super::test_helper::*;
    use super::*;
    use nimbeam_core::PullCheck;

    #[test]
    fn failed_checks_go_back_to_the_agent_at_most_three_times() -> Result {
        let temp = TempDir::new()?;
        let dir = &temp.timeline();
        let mut s = sample();
        s.stage.available = vec![s.setup.lead()];
        s.settings.prefs.fix_checks = true;
        s.current = None;
        let id = s.stage.threads[0].id;
        s.stage.threads[0].pull = Some(PullWatch {
            repo: "github.com/a/b".into(),
            number: 7,
            ..PullWatch::default()
        });
        let fails = |s: &mut State, head: &str, running, now| {
            let report = PullReport {
                open: true,
                head: head.into(),
                failed: vec![PullCheck {
                    name: "Tests".into(),
                    link: String::new(),
                }],
                running,
                ..PullReport::default()
            };
            heard(s, id, "github.com/a/b", 7, Ok(report), now);
            fix_checks(s, dir, now)
        };
        fails(&mut s, "a", true, 1);
        assert!(s.stage.threads[0].cues.is_empty());
        for (k, head) in ["a", "b", "c", "d"].into_iter().enumerate() {
            fails(&mut s, head, false, 2);
            fails(&mut s, head, false, 3);
            let cues = std::mem::take(&mut s.stage.threads[0].cues);
            assert_eq!(cues.len(), usize::from(k < 3));
            assert_eq!(s.unread.contains_key(&id), k == 3);
        }
        Ok(())
    }
}
