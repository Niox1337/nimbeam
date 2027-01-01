use crate::*;
use nimbeam_locale::{t, tr};

#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, Default)]
pub enum Mode {
    ReadOnly,
    #[default]
    Ask,
    Auto,
    Bypass,
}

impl<'de> serde::Deserialize<'de> for Mode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(d)? {
            serde_json::Value::String(s) => Ok(match s.as_str() {
                "Ask" => Self::Ask,
                "Auto" => Self::Auto,
                "Bypass" => Self::Bypass,
                _ => Self::ReadOnly,
            }),
            serde_json::Value::Bool(on) => Ok(if on { Self::Ask } else { Self::ReadOnly }),
            _ => Err(serde::de::Error::custom("expected a mode or boolean")),
        }
    }
}

impl Mode {
    pub fn allowed(self, bypass: bool) -> Self {
        if self == Self::Bypass && !bypass {
            Self::Ask
        } else {
            self
        }
    }
}

pub(crate) fn accept_plan(g: &mut Stage, i: usize, seat: Seat) {
    let Some(t) = g.threads.get_mut(i) else {
        return;
    };
    let Some(prompt) = g.plans.remove(&seat.thread) else {
        return;
    };
    t.entries.push(Entry {
        kind: EntryKind::Prompt,
        agent: seat.agent,
        account: seat.account,
        text: prompt.request(),
        from: prompt.from,
        ..Default::default()
    });
    g.saves.push(seat.thread);
    g.plan_results.push((seat.thread, prompt, String::new()));
}

pub(crate) fn return_plan(g: &mut Stage, i: usize, seat: Seat) {
    let Some(t) = g.threads.get(i) else { return };
    let Some(prompt) = g.plans.remove(&seat.thread) else {
        return;
    };
    let error = t
        .entries
        .last()
        .filter(|e| e.kind == EntryKind::Fault)
        .map_or_else(
            || t!("Plan was not sent.").into(),
            |e| headline(tr(&e.text), 120),
        );
    g.plan_results.push((seat.thread, prompt, error));
}
