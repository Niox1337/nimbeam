use super::*;
pub fn wake_time(now: u64, choice: Snooze) -> Option<u64> {
    if choice == Snooze::Hour {
        return now.checked_add(HOUR_MS);
    }
    let local = cue_local(now);
    let day = local / DAY_MS;
    if choice == Snooze::Evening {
        if local % DAY_MS >= 18 * HOUR_MS {
            return None;
        }
        return Some(cue_instant((day * DAY_MS).checked_add(18 * HOUR_MS)?));
    }
    let days = if choice == Snooze::Tomorrow {
        1
    } else {
        7 - (day + 3) % 7
    };
    Some(cue_instant(
        (day + days).checked_mul(DAY_MS)?.checked_add(9 * HOUR_MS)?,
    ))
}
fn undo_inbox(s: &mut State, item: Undo, dir: &str) {
    let id = item.id;
    if item.action == PutAway::Archived {
        let Some(t) = s.inbox.archived.take() else {
            return;
        };
        if s.stage.find(id).is_some() || restore_archived(dir, id).is_err() {
            s.notice = t!("Could not restore this thread.").into();
            return;
        }
        s.page
            .archive
            .iter_mut()
            .for_each(|l| l.retain(|old| old.id != id));
        restore_mark(&mut s.unread, &t);
        s.stage.restore(t);
        return;
    }
    let Some(i) = s.stage.find(id) else { return };
    if item.action == PutAway::Unpinned {
        s.stage.threads[i].pinned = true;
        s.stage.saves.push(id);
        return;
    }
    let news = s.stage.threads[i].inbox.unread.or(item.before.unread);
    let place = if matches!(item.before.place, Place::Settled(_)) && !can_settle(s, id) {
        Place::Active
    } else {
        item.before.place
    };
    s.held = None;
    s.place(i, place);
    if let Some(mark) = news {
        s.remind(i, mark)
    }
}
pub fn inbox_work(s: &mut State, dir: &str, now_ns: u64) -> bool {
    let mut changed = false;
    if let Some((id, choice)) = s.inbox.pending.take()
        && let Some(i) = s.stage.find(id)
        && s.stage.question(id).is_none()
    {
        if let Some(at) = wake_time(s.now_ms, choice) {
            s.put_away(i, Place::Snoozed(at))
        } else {
            s.notice = t!("This evening has passed.").into()
        }
        changed = true
    }
    if let Some(item) = s.inbox.undo {
        let place = s
            .stage
            .find(item.id)
            .map(|i| s.stage.threads[i].inbox.place);
        let valid = match item.action {
            PutAway::Archived | PutAway::Unpinned => true,
            PutAway::Settled => matches!(place, Some(Place::Settled(_))),
            PutAway::Snoozed => matches!(place, Some(Place::Snoozed(_))),
        };
        if s.inbox.undo_ns == 0 {
            s.inbox.undo_ns = now_ns.saturating_add(5_000_000_000)
        }
        let expired = now_ns >= s.inbox.undo_ns;
        if s.inbox.requested || expired || !valid {
            if valid && !expired && s.inbox.requested {
                undo_inbox(s, item, dir)
            }
            s.inbox.forget(item.id);
            changed = true
        }
    }
    changed
}
pub fn wake_threads(s: &mut State, now_ns: u64) -> bool {
    let mut changed = false;
    let mut labels = HashMap::new();
    s.inbox.due_ns = 0;
    for i in 0..s.stage.threads.len() {
        let t = &s.stage.threads[i];
        let Place::Snoozed(at) = t.inbox.place else {
            continue;
        };
        if at <= s.now_ms {
            s.wake(i);
            changed = true;
            continue;
        }
        deadline(&mut s.inbox.due_ns, now_ns, at - s.now_ms);
        labels.insert(t.id, cue_label(cue_local(at), s.cue.local));
    }
    if labels != s.inbox.labels {
        s.inbox.labels = labels;
        changed = true
    }
    changed
}
