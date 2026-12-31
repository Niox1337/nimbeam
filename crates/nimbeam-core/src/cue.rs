use crate::*;

#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum Repetition {
    #[default]
    Once,
    Daily,
    Weekdays,
}

/// Local times count milliseconds on the calendar without a zone offset.
/// Instants count milliseconds since the Unix epoch.
#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum Trigger {
    Instant(#[serde(with = "crate::payload")] u64),
    Local(#[serde(with = "crate::payload")] u64),
    After(#[serde(with = "crate::payload")] u64),
    #[default]
    Waiting,
    Missed(#[serde(with = "crate::payload")] u64),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Cue {
    pub id: u64,
    pub prompt: Prompt,
    pub setup: Setup,
    pub trigger: Trigger,
    #[serde(default)]
    pub repeat: Repetition,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub fault: Option<u64>,
    /// Set for a repeated cue that only runs in a free thread whose files have changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<Skip>,
}

/// What a cue knows of its last run.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Skip {
    /// The entry with its prompt.
    pub entry: Option<usize>,
    /// The state of the files when it began.
    pub files: String,
    /// Why the cue has not run since then, if it was due.
    pub last: Option<Skipped>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Skipped {
    Busy,
    Unchanged,
}

pub const DAY_MS: u64 = 86400000;
pub const HOUR_MS: u64 = 3600000;

#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash)]
pub enum CueChoice {
    Hour,
    Tonight,
    Tomorrow,
    Custom,
    Reset(u64),
    After(u64),
}

/// The caller supplies both local readings because the offset can change within the hour.
pub fn cue_trigger(
    choice: CueChoice,
    repeat: Repetition,
    text: &str,
    now: u64,
    local: u64,
    hour_local: u64,
) -> Option<Trigger> {
    let today = local - local % DAY_MS;
    let at = match choice {
        CueChoice::Hour if allowed_day(hour_local, repeat) => {
            return now.checked_add(HOUR_MS).map(Trigger::Instant);
        }
        CueChoice::Hour => hour_local,
        CueChoice::Tonight => today.checked_add(21 * HOUR_MS).filter(|at| *at > local)?,
        CueChoice::Tomorrow => today.checked_add(DAY_MS + 9 * HOUR_MS)?,
        CueChoice::Custom => cue_time(text, local)?,
        CueChoice::Reset(ms) => return (ms > now).then_some(Trigger::Instant(ms)),
        CueChoice::After(id) => return Some(Trigger::After(id)),
    };
    Some(Trigger::Local(cue_day(at, repeat)))
}

fn allowed_day(local: u64, repeat: Repetition) -> bool {
    repeat != Repetition::Weekdays || (local / DAY_MS + 3) % 7 < 5
}

pub fn cue_day(mut local: u64, repeat: Repetition) -> u64 {
    while !allowed_day(local, repeat) {
        let Some(next) = local.checked_add(DAY_MS) else {
            return u64::MAX;
        };
        local = next;
    }
    local
}

pub fn cue_time(text: &str, today: u64) -> Option<u64> {
    let (hour, minute) = text.trim().split_once(':')?;
    if !(1..=2).contains(&hour.len())
        || minute.len() != 2
        || !hour
            .bytes()
            .chain(minute.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let hour = hour.parse::<u64>().ok()?;
    let minute = minute.parse::<u64>().ok()?;
    if hour >= 24 || minute >= 60 {
        return None;
    }
    let at = (today - today % DAY_MS).checked_add((hour * 60 + minute) * 60000)?;
    if at > today {
        Some(at)
    } else {
        at.checked_add(DAY_MS)
    }
}

pub fn occurrence(first: u64, repeat: Repetition, local: u64) -> u64 {
    if repeat == Repetition::Once || local <= first {
        return first;
    }
    let mut at = first + (local - first) / DAY_MS * DAY_MS;
    while at > first && !allowed_day(at, repeat) {
        at -= DAY_MS;
    }
    at
}

impl Thread {
    pub fn cue_id(&self, now: u64) -> u64 {
        let mut id = self
            .cues
            .iter()
            .fold(now, |id, c| id.max(c.id.saturating_add(1)));
        while self.cues.iter().any(|c| c.id == id) {
            id = id.wrapping_add(1);
        }
        id
    }

    pub fn release_cue(&mut self, k: usize, due: u64, local: u64, now: u64) -> Option<Cue> {
        if now < due {
            return None;
        }
        let item = self.cues.get_mut(k)?;
        match item.trigger {
            Trigger::Local(first) if local >= first => {}
            Trigger::Instant(_) => {}
            _ => return None,
        }
        let mut c = if item.repeat == Repetition::Once {
            self.cues.remove(k)
        } else {
            let c = item.clone();
            item.trigger = Trigger::Local(cue_day(local.saturating_add(DAY_MS), item.repeat));
            c
        };
        if now - due < 600000 {
            return Some(c);
        }
        if !self
            .cues
            .iter()
            .any(|old| old.trigger == Trigger::Missed(c.id))
        {
            c.trigger = Trigger::Missed(c.id);
            if c.repeat != Repetition::Once {
                c.id = self.cue_id(now);
            }
            c.repeat = Repetition::Once;
            self.cues.push(c);
        }
        None
    }
}

impl Thread {
    /// Whether the last thing in the thread is a plan that has not been carried out.
    fn plan_waits(&self) -> bool {
        let last = self.entries.iter().rfind(|e| e.kind != EntryKind::Step);
        let shown = if self.away.is_some() {
            self.run.is_none()
        } else {
            last.is_some_and(|e| e.kind == EntryKind::Score)
        };
        shown && self.workflow.is_empty() && !self.score.is_empty() && !all_done(&self.score)
    }
}

impl Stage {
    /// Whether a thread runs or has a plan that waits for the user.
    pub fn goes_on(&self, id: u64) -> bool {
        self.busy(id) || self.find(id).is_some_and(|i| self.threads[i].plan_waits())
    }
}

pub(crate) fn finish_cues(g: &mut Stage, id: u64, outcome: Outcome) {
    let goes_on = g.goes_on(id);
    if outcome == Outcome::Done && goes_on {
        return;
    }
    for t in &mut g.threads {
        for c in &mut t.cues {
            if c.trigger != Trigger::After(id) {
                continue;
            }
            // An agent that waits for a thread also hears of a failure.
            let told = c.prompt.from.is_some() && outcome == Outcome::Failed;
            if told && goes_on {
                continue;
            }
            c.trigger = if told || outcome == Outcome::Done {
                Trigger::Instant(g.usage.now_ms)
            } else {
                Trigger::Waiting
            };
            g.saves.push(t.id);
        }
    }
}
