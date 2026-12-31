use super::*;
pub fn civil(ms: u64, local: bool) -> Option<libc::tm> {
    let seconds = libc::time_t::try_from(ms / 1000).ok()?;
    let mut out = std::mem::MaybeUninit::<libc::tm>::uninit();
    #[cfg(unix)]
    // SAFETY: The output points to writable storage and seconds stays live during both calls.
    let ok = !unsafe {
        if local {
            libc::localtime_r(&seconds, out.as_mut_ptr())
        } else {
            libc::gmtime_r(&seconds, out.as_mut_ptr())
        }
    }
    .is_null();
    #[cfg(windows)]
    // SAFETY: Both pointers refer to live, correctly sized objects for the call.
    let ok = unsafe {
        if local {
            libc::localtime_s(out.as_mut_ptr(), &seconds)
        } else {
            libc::gmtime_s(out.as_mut_ptr(), &seconds)
        }
    } == 0;
    // SAFETY: The time conversion initialises the entire structure on success.
    ok.then(|| unsafe { out.assume_init() })
}
pub fn cue_offset(ms: u64) -> i64 {
    let Some(t) = civil(ms, true) else { return 0 };
    #[cfg(unix)]
    return t.tm_gmtoff * 1000;
    #[cfg(windows)]
    {
        let Some(u) = civil(ms, false) else { return 0 };
        let day = match (t.tm_year, t.tm_yday).cmp(&(u.tm_year, u.tm_yday)) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            _ => 1,
        };
        i64::from((day * 24 + t.tm_hour - u.tm_hour) * 60 + t.tm_min - u.tm_min) * 60000
    }
}
pub fn cue_local(ms: u64) -> u64 {
    ms.saturating_add_signed(cue_offset(ms))
}
pub fn cue_instant(local: u64) -> u64 {
    let before = cue_offset(local.saturating_sub(DAY_MS));
    let first = local.saturating_add_signed(-before);
    let offset = cue_offset(first);
    if before == offset {
        return first;
    }
    let second = local.saturating_add_signed(-offset);
    if cue_local(second) == local {
        second
    } else {
        first
    }
}
pub fn cue_label(local: u64, now: u64) -> String {
    let day = local / DAY_MS;
    let today = now / DAY_MS;
    let minutes = local / 60000;
    let time = format!("{}:{:02}", minutes / 60 % 24, minutes % 60);
    if day == today {
        return time;
    }
    if day == today + 1 {
        return t!("Tomorrow {time}", time);
    }
    let Some(date) = civil(local, false) else {
        return time;
    };
    let months = [
        t!("Jan"),
        t!("Feb"),
        t!("Mar"),
        t!("Apr"),
        t!("May"),
        t!("Jun"),
        t!("Jul"),
        t!("Aug"),
        t!("Sep"),
        t!("Oct"),
        t!("Nov"),
        t!("Dec"),
    ];
    t!(
        "{day} {month} {time}",
        day = format!("{:02}", date.tm_mday),
        month = months.get(date.tm_mon as usize).unwrap_or(&""),
        time
    )
}
/// The cues whose files are being read.
pub type CueReads = Vec<(CueKey, Worker<Option<FolderState>>)>;
/// Reads the state of the files for the cues that are due.
pub fn check_cues(s: &mut State, running: &mut CueReads, notify: &Notify) {
    running.retain(|(key, worker)| {
        let result = match worker.result() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            result => result.ok().flatten().unwrap_or_default(),
        };
        if let Some(check) = s.cue.checks.get_mut(key) {
            check.1 = CueCheck::Known(result);
            s.cue.due_ns = 1
        }
        false
    });
    for (&key, (_, check)) in &mut s.cue.checks {
        let CueCheck::Wanted(number) = *check else {
            continue;
        };
        let thread = s.stage.threads.iter().find(|t| t.id == key.0);
        let folder = thread.map(|t| t.folder.clone()).unwrap_or_default();
        let read = move || folder_state(&folder, key.0, number).ok();
        *check = match Worker::start(notify, read) {
            Ok(worker) => {
                running.push((key, worker));
                CueCheck::Reading
            }
            Err(_) => CueCheck::Known(FolderState::default()),
        }
    }
}
/// The repositories that the state of a folder names.
fn parts(state: &str) -> impl Iterator<Item = &str> {
    let lines = state.lines().filter_map(|line| line.rsplit_once(' '));
    lines.map(|(name, _)| name)
}
/// How long a due cue waits for the state of its files.
const CHECK_MS: u64 = 60_000;
/// Whether a due cue has to run, or nothing while that is not known.
fn cue_wanted(s: &mut State, i: usize, k: usize, due: u64) -> Option<bool> {
    let id = s.stage.threads[i].id;
    let busy = s.stage.goes_on(id);
    let t = &mut s.stage.threads[i];
    let failed = t.failed_at.is_some() || t.run.is_some();
    let entries = &t.entries;
    let c = &mut t.cues[k];
    let Some(skip) = c.skip.as_mut().filter(|_| c.repeat != Repetition::Once) else {
        return Some(true);
    };
    let key = (id, c.id, due);
    let checks = &mut s.cue.checks;
    checks.retain(|old, _| (old.0, old.1) != (id, c.id) || *old == key);
    if busy {
        s.cue.checks.remove(&key);
        skip.last = Some(Skipped::Busy);
        return Some(false);
    }
    let last = skip
        .entry
        .and_then(|k| entries.get(k))
        .filter(|e| e.kind == EntryKind::Prompt);
    let number = last.map_or(0, |e| e.checkpoint);
    let check = s.cue.checks.entry(key);
    let (since, check) = check.or_insert((s.now_ms, CueCheck::Wanted(number)));
    let state = match check {
        CueCheck::Known(state) => take(state),
        _ if s.now_ms.saturating_sub(*since) < CHECK_MS => return None,
        _ => FolderState::default(),
    };
    s.cue.checks.remove(&key);
    let before = if state.ended.is_empty() || !parts(&skip.files).eq(parts(&state.now)) {
        &skip.files
    } else {
        &state.ended
    };
    let same = !state.now.is_empty() && state.now == *before && !failed;
    skip.last = same.then_some(Skipped::Unchanged);
    if !same {
        skip.files = state.now
    }
    Some(!same)
}
/// Whether a due cue has to wait for the connection to its host, which is asked for. `asked` are
/// the hosts that were not connected before.
fn waits_for_host(s: &mut State, i: usize, asked: &[Target]) -> bool {
    let Some(host) = host_of(&s.stage.threads[i].folder) else {
        return false;
    };
    if is_connected(&host) && !asked.contains(&host) {
        s.offer();
        return false;
    }
    s.redialing.wanted.push(host);
    true
}
pub fn deliver_cue(s: &mut State, dir: &str, i: usize, mut c: Cue) {
    let id = s.stage.threads[i].id;
    let jobs = s.stage.jobs.len();
    let saves = s.stage.saves.len();
    let before = s.stage.threads[i].clone();
    if c.fault.is_some() {
        c.setup.mode = before.mode
    } else if c.prompt.from.is_some() {
        c.setup = before.setup()
    }
    c.setup.folder.clone_from(&before.folder);
    if s.stage
        .submit(Some(id), c.prompt.clone(), c.setup.clone(), s.now_ms, true)
        .is_some()
    {
        s.stage.saves.truncate(saves);
        let t = &mut s.stage.threads[i];
        let entry = t.entries.iter().rposition(|e| e.kind == EntryKind::Prompt);
        if let Some(own) = t.cues.iter_mut().find(|own| own.id == c.id)
            && let (Some(skip), Some(entry)) = (&mut own.skip, entry)
        {
            (skip.entry, skip.last) = (Some(entry), None)
        }
        if save_thread(dir, &s.stage.threads[i], &mut s.unsaved).is_ok() {
            if s.current == Some(id) {
                s.to_end = true
            }
            return;
        }
        s.stage.jobs.truncate(jobs);
        s.stage.preparations.retain(|w| w.thread != id);
        s.stage.threads[i] = before;
        s.notice = t!("The cue could not be saved. Nothing was sent.").into()
    } else {
        s.notice = t!("The cued agent is unavailable.").into()
    }
    let own = s.stage.threads[i]
        .cues
        .iter_mut()
        .find(|own| own.id == c.id);
    if let Some(skip) = own.and_then(|own| own.skip.as_mut()) {
        *skip = Skip::default()
    }
    if c.repeat != Repetition::Once {
        c.id = s.stage.threads[i].cue_id(s.now_ms)
    }
    c.trigger = Trigger::Waiting;
    c.repeat = Repetition::Once;
    s.stage.threads[i].cues.push(c);
    s.stage.news.push((id, News::Failed));
    s.stage.saves.push(id)
}
pub fn deadline(next: &mut u64, now: u64, delta_ms: u64) {
    let at = now.saturating_add(delta_ms.saturating_mul(1_000_000));
    if *next == 0 || at < *next {
        *next = at
    }
}
pub fn run_cues(s: &mut State, dir: &str, now_ns: u64) -> bool {
    let mut changed = false;
    s.cue.due_ns = 0;
    let asked = take(&mut s.redialing.wanted);
    let mut labels = HashMap::new();
    let local = cue_local(s.now_ms);
    if s.cue.open {
        let reset = cue_reset(s);
        if let Some(at) = reset {
            labels.insert(at, cue_label(cue_local(at), local));
        }
        changed = reset != s.cue.reset || local / 60000 != s.cue.local / 60000;
        s.cue.reset = reset
    }
    s.cue.local = local;
    let first = s.git.first.as_mut().and_then(|w| w.cue.as_mut());
    let copying = s.sending.copy.as_mut().and_then(|c| match &mut c.store {
        Some(Storing::Cue(c, _)) => Some(&mut c.trigger),
        _ => None,
    });
    let held = s.project.copies.iter_mut().filter_map(|c| c.cue.as_mut());
    for trigger in first
        .map(|c| &mut c.trigger)
        .into_iter()
        .chain(copying)
        .chain(held.map(|c| &mut c.1))
    {
        if let Trigger::After(thread) = *trigger
            && !s.stage.goes_on(thread)
        {
            *trigger = if s
                .stage
                .news
                .iter()
                .any(|&(id, n)| id == thread && matches!(n, News::Finished | News::Ready))
            {
                Trigger::Instant(s.now_ms)
            } else {
                Trigger::Waiting
            }
        }
    }
    for i in 0..s.stage.threads.len() {
        let id = s.stage.threads[i].id;
        let mut next_index = 0;
        while next_index < s.stage.threads[i].cues.len() {
            let k = next_index;
            next_index += 1;
            if stale_continuation(&s.stage, i, k) {
                s.stage.threads[i].cues.remove(k);
                s.guard.checks.remove(&id);
                s.stage.saves.push(id);
                if s.notice.is_empty() {
                    s.notice = t!("Continuation cancelled. The thread has moved on.").into()
                }
                changed = true;
                next_index = k;
                continue;
            }
            let c = &s.stage.threads[i].cues[k];
            let trigger = c.trigger;
            let repeat = c.repeat;
            let first = match trigger {
                Trigger::Instant(ms) => cue_local(ms),
                Trigger::Local(ms) => ms,
                Trigger::After(thread) => {
                    if !s.stage.goes_on(thread) {
                        s.stage.threads[i].cues[k].trigger = Trigger::Waiting;
                        s.stage.saves.push(id);
                        changed = true
                    }
                    continue;
                }
                Trigger::Missed(_) | Trigger::Waiting => continue,
            };
            let at = occurrence(first, repeat, local);
            let mut due = match trigger {
                Trigger::Instant(ms) if at == first => ms,
                _ => cue_instant(at),
            };
            if due <= s.now_ms && !s.finding && s.git.thread != Some(id) && !s.project.preparing(id)
            {
                if s.now_ms - due < 600000 && waits_for_host(s, i, &asked) {
                    deadline(&mut s.cue.due_ns, now_ns, 1000);
                    continue;
                }
                if s.now_ms - due < 600000 && !ensure_entries(s, dir, i) {
                    s.stage.threads[i].cues[k].trigger = Trigger::Waiting;
                    s.stage.news.push((id, News::Failed));
                    s.stage.saves.push(id);
                    changed = true;
                    continue;
                }
                if s.stage.threads[i].cues[k].fault.is_some()
                    && s.now_ms - due < 600000
                    && !continuation_ready(s, i, k, due)
                {
                    deadline(&mut s.cue.due_ns, now_ns, 1000);
                    if s.stage.threads[i].cues[k].trigger != trigger {
                        changed = true;
                        s.stage.saves.push(id);
                        next_index = k
                    }
                    continue;
                }
                let wanted = if s.now_ms - due < 600000 {
                    cue_wanted(s, i, k, due)
                } else {
                    Some(true)
                };
                let Some(wanted) = wanted else {
                    deadline(&mut s.cue.due_ns, now_ns, 1000);
                    continue;
                };
                let released = s.stage.threads[i].release_cue(k, due, at, s.now_ms);
                if let Some(c) = released.filter(|_| wanted) {
                    deliver_cue(s, dir, i, c)
                } else {
                    s.stage.saves.push(id)
                }
                changed = true;
                if repeat == Repetition::Once {
                    next_index = k;
                    continue;
                }
                if let Trigger::Local(next) = s.stage.threads[i].cues[k].trigger {
                    due = cue_instant(next)
                }
            }
            if due > s.now_ms {
                deadline(&mut s.cue.due_ns, now_ns, due - s.now_ms)
            }
            if s.current == Some(id) {
                labels.insert(
                    s.stage.threads[i].cues[k].id,
                    cue_label(cue_local(due), local),
                );
            }
        }
    }
    if labels != s.cue.labels {
        changed = true;
        s.cue.labels = labels
    }
    changed
}
