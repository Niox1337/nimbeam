use super::*;
pub fn quiet_seconds(s: &State, now_ns: u64) -> u64 {
    let Some(id) = s.current else { return 0 };
    let Some(&last) = s.stage.heard_ns.get(&id) else {
        return 0;
    };
    let seconds = now_ns.saturating_sub(last) / 1_000_000_000;
    if seconds < 20 || s.in_settings || s.file.open() || s.stage.question(id).is_some() {
        0
    } else {
        seconds
    }
}
pub fn status_available(s: &State, which: Meter) -> bool {
    let Some(i) = s.at() else { return false };
    let t = &s.stage.threads[i];
    if s.stage.question(t.id).is_some() {
        return false;
    }
    if which == Meter::Plan {
        return !t.plan.is_empty();
    }
    s.stage
        .waits
        .get(&t.id)
        .is_some_and(|w| w.retry_ms > 0 && !w.error.is_empty())
}
pub fn poll_status(s: &mut State, now_ns: u64, visible: bool) {
    s.meters.thread = s.current;
    s.meters.quiet = if visible { quiet_seconds(s, now_ns) } else { 0 };
    let retry = s
        .current
        .and_then(|id| s.stage.waits.get(&id))
        .map_or(0, |w| w.retry_ms);
    if retry != s.meters.retry_ms {
        s.meters.retry_ms = retry;
        s.meters.retry_time.clear();
        if retry > 0
            && let Some(t) = civil(retry, true).or_else(|| civil(retry, false))
        {
            s.meters.retry_time = format!("{:02}:{:02}:{:02}", t.tm_hour, t.tm_min, t.tm_sec)
        }
    }
    if let Some(which @ (Meter::Plan | Meter::Retry)) = s.meters.open
        && !status_available(s, which)
    {
        s.meters.open = None
    }
}
impl State {
    /// Absolute wall time of the next change, using the same monotonic origin as checkpoint_now.
    pub fn due_ms(&self, now_ns: u64) -> Option<u64> {
        let mut next = [
            self.inbox.due_ns,
            self.inbox.undo_ns,
            self.cue.due_ns,
            self.composer.drafts.due_ns,
            self.guard.expiry_ns,
            self.sending.drag.as_ref().map_or(0, |d| d.scroll_ns),
        ]
        .into_iter()
        .filter(|&at| at > 0)
        .min()
        .unwrap_or(u64::MAX);
        for job in &self.stage.jobs {
            if !job.checked && job.checkpoint_due != 0 {
                next = next.min(job.checkpoint_due)
            }
        }
        if self.front
            && !self.in_settings
            && !self.file.open()
            && let Some(id) = self.current
            && self.stage.question(id).is_none()
        {
            if let Some(&last) = self.stage.heard_ns.get(&id) {
                let seconds = quiet_seconds(self, now_ns);
                next = next
                    .min(last.saturating_add((seconds + 1).max(20).saturating_mul(1_000_000_000)))
            }
            if let Some(w) = self.stage.waits.get(&id)
                && w.retry_ms > self.now_ms
            {
                let left = w.retry_ms - self.now_ms;
                deadline(&mut next, now_ns, (left - 1) % 1000 + 1)
            }
        }
        if self.cue.open || self.timeline.search.open {
            deadline(&mut next, now_ns, 60000 - self.now_ms % 60000)
        }
        (next != u64::MAX).then(|| {
            self.now_ms
                .saturating_add(next.saturating_sub(now_ns).div_ceil(1_000_000))
        })
    }
}
