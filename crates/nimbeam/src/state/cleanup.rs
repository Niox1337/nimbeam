use super::*;
use nimbeam_core::{Place, archive, delete_expired, pack_archive, unchanged_for};
use nimbeam_locale::t;
use std::time::{Duration, Instant};

pub const DAY_CHOICES: [u64; 5] = [7, 30, 90, 180, 365];
/// The time between two passes, six hours.
const PASS_NS: u64 = 6 * 3_600_000_000_000;

/// The threads that are archived, compressed and deleted by their age.
#[derive(Default)]
pub struct Cleanup {
    pub due_ns: u64,
    /// The settings of the last pass.
    after: (u64, u64),
    old: Vec<u64>,
    pack: bool,
    confirmed: Option<HashSet<u64>>,
}

pub(super) fn expired_ids(dir: &str, n: u64) -> HashSet<u64> {
    nimbeam_core::expired(dir, days(n))
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

pub(super) fn checked_expiry(s: &mut State, n: u64, count: Option<usize>, ids: HashSet<u64>) {
    if s.page.confirm != Some(Confirmation::DeleteAfter(n))
        || matches!(s.page.work, Some(SettingsWork::Expired(..)))
    {
        return;
    }
    if count.is_some_and(|shown| ids.len() <= shown) {
        let prefs = &mut s.settings.prefs;
        prefs.delete_after = n;
        s.cleanup = Cleanup {
            after: (prefs.archive_after, n),
            confirmed: Some(ids),
            ..Default::default()
        };
        s.save_settings = true;
        s.dismiss_settings()
    } else {
        s.page.expired = Some(ids.len());
        s.focus = Some(Focus::Menu("cancel"))
    }
}

pub fn days(n: u64) -> Duration {
    Duration::from_secs(n.saturating_mul(86400))
}

/// Whether nothing of a thread is open, running, planned or unseen.
fn at_rest(s: &State, t: &Thread) -> bool {
    let id = t.id;
    s.current != Some(id)
        && !t.pinned
        && t.queue.is_empty()
        && t.cues.is_empty()
        && matches!(t.run, None | Some(RunMark::Turn(Phase::Idle)))
        && !matches!(t.inbox.place, Place::Snoozed(_))
        && !s.unread.contains_key(&id)
        && !s.stage.busy(id)
        && s.stage.question(id).is_none()
        && !s.stage.saves.contains(&id)
        && !s.unsaved.contains(&id)
        && !s.has_thread_edits(id)
        && s.git.thread != Some(id)
        && !s.history.active.contains_key(&id)
        && s.running_programs(Some(id)) == 0
        && s.composer.drafts.saved.iter().all(|d| d.thread != Some(id))
}

/// What a pass has found.
#[derive(Default)]
pub struct Cleaned {
    old: Vec<u64>,
    /// The deleted threads with their folders.
    deleted: Vec<(u64, String)>,
    /// The number of expired threads that could not be deleted.
    left: usize,
}

pub fn clean_up(
    s: &mut State,
    dir: &str,
    job: &mut Option<Worker<Cleaned>>,
    notify: &Notify,
    now: u64,
) {
    if let Some(worker) = job {
        match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => {}
            Ok(found) => {
                for (id, folder) in &found.deleted {
                    s.history.forget(*id, folder);
                    if s.composer
                        .drafts
                        .saved
                        .iter()
                        .any(|d| d.thread == Some(*id))
                    {
                        forget_draft(s, dir, *id)
                    }
                }
                s.cleanup.old = found.old;
                match found.left {
                    0 => {}
                    1 => s.notice = t!("1 archived thread could not be deleted.").into(),
                    n => s.notice = t!("{n} archived threads could not be deleted.", n),
                }
                if s.in_settings && s.page.work.is_none() {
                    s.page.work = match s.page.section {
                        Section::Archive => Some(SettingsWork::Load),
                        Section::Storage => Some(SettingsWork::Sizes),
                        _ => None,
                    }
                }
            }
        }
        *job = None
    }
    let prefs = &s.settings.prefs;
    let after = (prefs.archive_after, prefs.delete_after);
    if after != s.cleanup.after {
        s.cleanup = Cleanup {
            after,
            ..Default::default()
        }
    }
    if after.0 == 0 {
        return;
    }
    let started = Instant::now();
    while let Some(id) = s.cleanup.old.pop() {
        if let Some(i) = s.stage.find(id)
            && at_rest(s, &s.stage.threads[i])
            && !saving(dir, id)
            && unchanged_for(dir, id, days(after.0))
            && archive(dir, id).is_ok()
        {
            s.tabs.forget(id);
            s.stage.forget(id);
            s.stage.threads.remove(i);
        }
        if started.elapsed() > Duration::from_millis(8) {
            return notify();
        }
    }
    let dir = dir.to_owned();
    if take(&mut s.cleanup.pack) {
        *job = Worker::start(notify, move || {
            pack_archive(&dir);
            Cleaned::default()
        })
        .ok()
    } else if now >= s.cleanup.due_ns {
        s.cleanup.due_ns = now.saturating_add(PASS_NS);
        s.cleanup.pack = true;
        let confirmed = s.cleanup.confirmed.take();
        let threads = s.stage.threads.iter().filter(|t| at_rest(s, t));
        let threads: Vec<_> = threads.map(|t| t.id).collect();
        *job = Worker::start(notify, move || {
            let old = |id: &u64| unchanged_for(&dir, *id, days(after.0));
            let mut found = Cleaned {
                old: threads.into_iter().filter(old).collect(),
                ..Default::default()
            };
            if after.1 > 0 {
                (found.deleted, found.left) = delete_expired(&dir, days(after.1), |id| {
                    confirmed.as_ref().is_none_or(|ids| ids.contains(&id))
                })
            }
            found
        })
        .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_helper::*;
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn archive_deletion_needs_the_updated_count() -> Result {
        let temp = TempDir::new()?;
        let dir = &temp.timeline();
        let mut s = sample();
        s.settings.prefs.archive_after = 7;
        for id in 1..=3 {
            let mut t = s.stage.threads[0].clone();
            t.id = id;
            save(dir, &t)?;
            archive(dir, id)?;
        }
        pack_archive(dir);
        let age = |id| {
            fs::File::options()
                .write(true)
                .open(format!("{}/archive/{id}.json.zst", temp.0))?
                .set_modified(SystemTime::now() - days(8))
        };
        let what = Confirmation::DeleteAfter(7);
        let check = |s: &mut State| {
            assert_eq!(s.page.expired, None);
            let Some(SettingsWork::Expired(n, count)) = s.page.work.take() else {
                panic!("Expected an archive count")
            };
            checked_expiry(s, n, count, expired_ids(dir, n))
        };
        age(1)?;
        preference(&mut s, Preference::Ask(what));
        preference(&mut s, Preference::Confirm(what));
        check(&mut s);
        assert_eq!(s.page.expired, Some(1));
        age(2)?;
        preference(&mut s, Preference::Confirm(what));
        check(&mut s);
        assert_eq!(s.page.confirm, Some(what));
        assert_eq!(s.page.expired, Some(2));
        assert_eq!(s.settings.prefs.delete_after, 0);
        preference(&mut s, Preference::Confirm(what));
        s.dismiss_settings();
        check(&mut s);
        assert!(!s.save_settings);
        preference(&mut s, Preference::Ask(what));
        check(&mut s);
        preference(&mut s, Preference::Confirm(what));
        check(&mut s);
        assert!(s.page.confirm.is_none() && s.save_settings);
        age(3)?;
        let notify: Notify = std::sync::Arc::new(|| ());
        for (now, count) in [(0, 2), (1, 0), (PASS_NS, 1)] {
            let mut job = None;
            clean_up(&mut s, dir, &mut job, &notify, now);
            let result = job.unwrap().finish().unwrap();
            assert_eq!(result.deleted.len(), count);
            assert_eq!(in_archive(dir, 3), now < PASS_NS);
        }
        Ok(())
    }

    #[test]
    fn only_old_threads_that_nobody_needs_leave_the_timeline() -> Result {
        let temp = TempDir::new()?;
        let dir = &temp.timeline();
        let mut s = sample();
        for id in 1..=4 {
            let mut t = s.stage.threads[0].clone();
            t.id = id;
            t.pinned = id == 1;
            s.stage.restore(t)
        }
        s.unread.insert(2, News::Finished);
        for t in &s.stage.threads {
            save(dir, t)?;
            if t.id != 3 {
                let path = format!("{dir}/{}.json", t.id);
                let file = fs::File::options().write(true).open(path)?;
                file.set_modified(SystemTime::now() - days(8))?
            }
        }
        let (mut job, mut now) = (None, 1);
        let notify: Notify = std::sync::Arc::new(|| ());
        let mut pass = |s: &mut State| {
            now += PASS_NS;
            for _ in 0..100 {
                clean_up(s, dir, &mut job, &notify, now);
                std::thread::sleep(Duration::from_millis(1))
            }
        };
        pass(&mut s);
        assert_eq!(s.stage.threads.len(), 5);
        s.settings.prefs.archive_after = 7;
        pass(&mut s);
        let left: Vec<_> = s.stage.threads.iter().map(|t| t.id).collect();
        assert_eq!(left, [7, 3, 2, 1]);
        assert!(fs::exists(format!("{}/archive/4.json.zst", temp.0))?);
        Ok(())
    }
}
