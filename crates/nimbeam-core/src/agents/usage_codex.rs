use crate::*;
use nimbeam_locale::mark;
use serde_json::Value;

fn codex_bucket(v: &Value, r: &mut Reading) {
    let id = text_at(v, "limitId");
    let mut group = text_at(v, "limitName");
    if group.is_empty() && id != "codex" {
        group = id
    }
    let model = if id == "codex" {
        ""
    } else {
        text_at(v, "normalModelSlug")
    };
    for field in [mark!("primary"), mark!("secondary")] {
        let window = &v[field];
        let Some(used) = count_at(window, "usedPercent") else {
            continue;
        };
        let name = match count_at(window, "windowDurationMins") {
            Some(300) => mark!("5 hours").into(),
            Some(10080) => mark!("Week").into(),
            Some(n) => format!("{n} min"),
            None => field.into(),
        };
        r.limits.push(Limit {
            group: group.into(),
            name,
            model: model.into(),
            used: used.min(100),
            reset: count_at(window, "resetsAt").unwrap_or_default() as i64,
            ..Default::default()
        });
    }
    let limit = &v["individualLimit"];
    if text_at(limit, "limit") != "unlimited"
        && let Some(left) = count_at(limit, "remainingPercent")
    {
        r.limits.push(Limit {
            group: group.into(),
            name: mark!("Budget").into(),
            used: 100 - left.min(100),
            reset: count_at(limit, "resetsAt").unwrap_or_default() as i64,
            ..Default::default()
        })
    }
}

pub(crate) fn codex_usage(v: &Value) -> Reading {
    let mut r = Reading::default();
    if let Some(all) = v["rateLimitsByLimitId"].as_object() {
        for bucket in all.values() {
            codex_bucket(bucket, &mut r)
        }
    }
    if r.limits.is_empty() {
        codex_bucket(&v["rateLimits"], &mut r)
    }
    let saved = &v["rateLimitResetCredits"];
    if let Some(count) = count_at(saved, "availableCount") {
        let usable = |row: &&Value| text_at(row, "status") == "available";
        let mut list: Vec<_> = rows(&saved["credits"])
            .iter()
            .filter(usable)
            .map(|row| Reset {
                id: text_at(row, "id").into(),
                expires: row["expiresAt"].as_i64().unwrap_or_default(),
            })
            .collect();
        list.sort_by_key(|reset| (reset.expires == 0, reset.expires));
        r.resets = Some(Resets {
            count,
            list,
            ..Default::default()
        })
    }
    r
}

/// `turn` is the one that runs. Codex also reports an earlier one when it opens a session.
pub(crate) fn codex_tokens(v: &Value, turn: &str) -> Option<Event> {
    let u = v.get("tokenUsage")?;
    let c = Context {
        size: count_at(u, "modelContextWindow").unwrap_or_default(),
        used: count_at(&u["last"], "totalTokens").unwrap_or_default(),
        tokens: count_at(&u["total"], "totalTokens"),
        ..Default::default()
    };
    let last = |name| count_at(&u["last"], name).unwrap_or_default();
    let new = last("inputTokens").saturating_sub(last("cachedInputTokens"));
    let own = !turn.is_empty() && text_at(v, "turnId") == turn;
    Some(Event::Meter(Reading {
        context: Some(c),
        fresh: if own { new + last("outputTokens") } else { 0 },
        ..Default::default()
    }))
}
