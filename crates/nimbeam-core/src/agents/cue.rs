use crate::*;

impl Usage {
    pub fn cue_reset(&self, setup: &Setup, model: &str, exhausted: bool) -> Option<u64> {
        let a = self.accounts.get(&setup.lead().key())?;
        if a.failed {
            return None;
        }
        let mut full = None;
        let mut session = None;
        for l in &a.data.limits {
            if !(1..=9223372036).contains(&l.reset) {
                continue;
            }
            let at = l.reset as u64 * 1000;
            if at <= self.now_ms || !l.applies(model) {
                continue;
            }
            if l.used == 100 {
                full = Some(at.max(full.unwrap_or(at)))
            }
            if l.name == "5 hours" {
                session = Some(at.min(session.unwrap_or(at)))
            }
        }
        if exhausted { full } else { full.or(session) }
    }
}

impl Thread {
    pub fn limit_reset(&self, usage: &Usage) -> Option<u64> {
        let e = self.failed_at?;
        let entry = self.entries.get(e)?;
        if e + 1 != self.entries.len()
            || self.orchestra
            || entry.kind != EntryKind::Fault
            || entry.agent != self.conductor
            || self.cues.iter().any(|c| c.fault == Some(e as u64))
        {
            return None;
        }
        let prefix = format!("{} ({})\n", self.conductor.label(), self.model);
        let detail = entry.text.strip_prefix(&prefix).unwrap_or(&entry.text);
        let hit = match self.conductor {
            Agent::Claude => [
                "You've hit your limit",
                "You've hit your usage limit",
                "You've hit your session limit",
            ]
            .iter()
            .any(|s| {
                detail.strip_prefix(s).is_some_and(|tail| {
                    tail.is_empty() || tail.starts_with(" ·") || tail.starts_with('.')
                })
            }),
            Agent::Codex => [
                "You’ve hit your usage limit.",
                "You’ve hit your usage limit for ",
                "You've reached your usage limit.",
            ]
            .iter()
            .any(|s| detail.starts_with(s)),
            _ => false,
        };
        if !hit {
            return None;
        }
        let model = if self.model.is_empty() {
            self.context(self.lead()).model
        } else {
            self.model.clone()
        };
        usage.cue_reset(&self.setup(), &model, true)
    }
}
