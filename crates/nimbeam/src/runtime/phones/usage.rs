use super::*;
use nimbeam_link::{Limit, Meter};

pub(super) fn refresh(s: &mut State) {
    let usage = &mut s.stage.usage;
    for &m in &s.stage.available {
        if m.can_read()
            && !usage.reading.contains(&m)
            && !usage.attempts.contains_key(&m.key())
            && usage
                .accounts
                .get(&m.key())
                .is_none_or(|a| s.now_ms.saturating_sub(a.at) > 60_000)
        {
            usage.request(m)
        }
    }
}

pub(super) fn meters(s: &State) -> Vec<Meter> {
    let u = &s.stage.usage;
    s.stage
        .available
        .iter()
        .map(|&m| {
            let a = u.allowance(m);
            let reading = u.waiting.contains(&m) || u.reading.contains(&m);
            let limits: Vec<_> = a
                .data
                .limits
                .iter()
                .map(|l| Limit {
                    name: if l.group.is_empty() {
                        l.name.clone()
                    } else {
                        format!("{} · {}", l.group, l.name)
                    },
                    used: l.used.min(100) as u8,
                    reset: crate::reset_label(l.reset, &u.day, s.now_ms),
                })
                .collect();
            let note = if a.failed {
                if s.stage.signed.get(&m.key()) == Some(&false) {
                    "Not signed in"
                } else {
                    "Refresh failed"
                }
                .into()
            } else if !a.data.balance.amounts.is_empty() {
                format!("Balance {}", a.data.balance.amounts.join(", "))
            } else if a.data.balance.missing {
                "Add an API key on the computer.".into()
            } else if let Some((_, today, month)) = u.totals(m, None) {
                use crate::view::usage::usd;
                format!("Today {} · This month {}", usd(today), usd(month))
            } else if let Some(cost) = a.data.money() {
                crate::view::usage::usd(cost)
            } else if limits.is_empty() && !reading {
                "No usage data yet".into()
            } else {
                String::new()
            };
            Meter {
                agent: s.settings.label(m).into(),
                logo: logo(m.agent),
                limits,
                note,
                reading,
            }
        })
        .collect()
}
