use crate::*;
use nimbeam_locale::{mark, t, tr};
use serde_json::Value;
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Category {
    pub name: String,
    pub tokens: u64,
}

/// The latest window and token count for one member of a thread.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Context {
    pub member: u64,
    pub model: String,
    pub used: u64,
    pub size: u64,
    pub categories: Vec<Category>,
    pub tokens: Option<u64>,
    pub session: String,
    pub earlier: u64,
    pub credits: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash, Default)]
pub enum Billing {
    #[default]
    Unknown,
    Subscription,
    Metered,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Limit {
    pub name: String,
    pub used: u64,
    pub reset: i64,
    pub group: String,
    pub model: String,
    pub scope: String,
    pub active: bool,
}

/// A saved reset, which fills up the limits once. It never expires when `expires` is 0.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Reset {
    pub id: String,
    pub expires: i64,
}

/// The saved resets of an account. The list can hold fewer than the count and begins with the
/// one that expires first.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Resets {
    pub count: u64,
    pub list: Vec<Reset>,
    /// When a kept answer was given, in milliseconds. It is 0 for one that was just read.
    pub seen: u64,
}

/// One message can report both a context window and a cumulative session cost in millionths of a dollar.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Reading {
    pub billing: Billing,
    pub balance: Balance,
    pub limits: Vec<Limit>,
    pub resets: Option<Resets>,
    pub context: Option<Context>,
    pub cost: Option<u64>,
    pub session: String,
    /// The tokens since the last report without those from a cache.
    pub fresh: u64,
}

impl Commands {
    pub fn offers_compact(&self, agent: Agent, folder: &str) -> bool {
        if agent != Agent::OpenCode {
            return matches!(
                agent,
                Agent::Claude | Agent::Codex | Agent::Antigravity | Agent::WorkBuddy | Agent::Pi
            );
        }
        self.lists
            .iter()
            .find(|l| l.matches(agent, folder))
            .is_some_and(|l| l.items.iter().any(|item| item.name == "compact"))
    }
}

impl Thread {
    pub fn context(&self, m: Member) -> Context {
        self.contexts
            .iter()
            .find(|c| c.member == m.key())
            .cloned()
            .unwrap_or_else(|| Context {
                member: m.key(),
                ..Default::default()
            })
    }
}

fn eq_fold(a: &str, b: &str) -> bool {
    fn fold(ch: char) -> char {
        if ch == 'ı' || ch == 'İ' {
            return ch;
        }
        let mut upper = ch.to_uppercase();
        let first = upper.next().unwrap_or(ch);
        let base = if upper.next().is_none() { first } else { ch };
        base.to_lowercase().next().unwrap_or(ch)
    }
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.chars().map(fold).eq(b.chars().map(fold))
    }
}

fn agy_group(model: &str) -> &'static str {
    let family = model.to_ascii_lowercase();
    if family.contains("gemini") {
        mark!("Gemini Models")
    } else if family.contains("claude") || family.contains("gpt") {
        mark!("Claude and GPT models")
    } else {
        ""
    }
}

impl Limit {
    /// The name as the user reads it.
    pub fn label(&self) -> Cow<'_, str> {
        let minutes = self.name.strip_suffix(" min");
        match minutes.and_then(|n| n.parse::<u64>().ok()) {
            Some(n) => t!("{n} min", n).into(),
            None => tr(&self.name).into(),
        }
    }

    /// The length of the window in minutes, if it is known.
    fn minutes(&self) -> Option<u64> {
        match self.name.as_str() {
            "5 hours" => Some(300),
            "Week" => Some(10_080),
            "Month" => Some(43_830),
            name => match name.strip_suffix(" min") {
                Some(n) => n.parse().ok(),
                None if self.scope.is_empty() && self.model.is_empty() => None,
                None => Some(10_080),
            },
        }
    }

    /// The share of the window that is still to come, which is also what steady use leaves. An
    /// unused limit has none.
    pub fn pace(&self, now_ms: u64) -> Option<f32> {
        let window = self.minutes().filter(|n| *n > 0)? as f32 * 60.;
        let left = (self.reset - (now_ms / 1000) as i64) as f32;
        (self.used > 0 && self.reset > 0 && left > 0. && left <= window).then(|| left / window)
    }

    pub(super) fn applies(&self, model: &str) -> bool {
        if !self.scope.is_empty() || !self.model.is_empty() {
            if model.is_empty() {
                return self.active;
            }
            if !eq_fold(model, &self.model)
                && (self.scope.is_empty()
                    || !model
                        .to_ascii_lowercase()
                        .contains(&self.scope.to_ascii_lowercase()))
            {
                return false;
            }
        }
        let group = agy_group(model);
        group.is_empty()
            || !matches!(
                self.group.as_str(),
                "Gemini Models" | "Claude and GPT models"
            )
            || self.group == group
    }
}

impl Reading {
    pub fn money(&self) -> Option<u64> {
        if self.billing == Billing::Metered {
            self.cost
        } else {
            None
        }
    }

    /// Whether a saved reset can be used: with less than 80% left, or with anything used in the
    /// last 48 hours before it expires.
    pub fn can_reset(&self, now_ms: u64) -> bool {
        let Some(saved) = self.resets.as_ref().filter(|r| r.count > 0) else {
            return false;
        };
        let covered = |l: &&Limit| l.group.is_empty() && l.name != "Budget";
        let used = self.limits.iter().filter(covered).map(|l| l.used).max();
        let ends = saved.list.first().map_or(0, |r| r.expires);
        let soon = ends > 0 && ends as u64 <= now_ms / 1000 + 48 * 3600;
        used.is_some_and(|used| used > 20 || soon && used > 0)
    }

    pub fn tightest(&self, model: &str) -> Option<u64> {
        self.limits
            .iter()
            .filter(|l| l.applies(model))
            .map(|l| l.used)
            .max()
    }
}

pub(crate) fn count_at(v: &Value, name: &str) -> Option<u64> {
    v[name].as_u64()
}

pub(crate) fn dollars(v: &Value, name: &str) -> Option<u64> {
    let n = v[name].as_f64()?;
    (0.0..1e12).contains(&n).then(|| (n * 1e6).round() as u64)
}

pub(crate) fn reset_time(text: &str) -> i64 {
    parse_rfc3339(text).unwrap_or_default() / 1_000_000_000
}

pub(crate) fn go_limits(text: &str) -> Option<Reading> {
    let v: Value = serde_json::from_str(text).ok()?;
    let windows = [
        ("rolling", mark!("5 hours")),
        ("weekly", mark!("Week")),
        ("monthly", mark!("Month")),
    ];
    let limits: Vec<_> = windows
        .into_iter()
        .filter_map(|(field, name)| {
            let row = &v["usage"][field];
            Some(Limit {
                name: name.into(),
                used: row["percent"].as_f64()?.clamp(0., 100.).round() as u64,
                reset: reset_time(text_at(row, "resetsAt")),
                ..Default::default()
            })
        })
        .collect();
    (!limits.is_empty()).then(|| Reading {
        billing: Billing::Subscription,
        limits,
        ..Default::default()
    })
}

pub(crate) fn claude_control(kind: &str) -> String {
    format!(
        "{{\"type\":\"control_request\",\"request_id\":\"{kind}\",\"request\":{{\"subtype\":\"{kind}\"}}}}\n"
    )
}

pub(crate) fn claude_reading(v: &Value, out: &mut Vec<Event>) {
    let reply = &v["response"];
    let body = &reply["response"];
    match text_at(reply, "request_id") {
        "get_context_usage" => {
            out.extend(claude_context(body).map(Event::Meter));
            out.push(Event::Send(claude_control("get_usage")))
        }
        "get_usage" => {
            out.extend(claude_usage(body).map(Event::Meter));
            out.push(Event::Finished)
        }
        _ => {}
    }
}

pub(crate) fn claude_usage(v: &Value) -> Option<Reading> {
    if v["subscription_type"].is_null() {
        return (v["rate_limits_available"].as_bool() == Some(false)).then(|| Reading {
            billing: Billing::Metered,
            cost: dollars(&v["session"], "total_cost_usd"),
            ..Default::default()
        });
    }
    let mut r = Reading {
        billing: Billing::Subscription,
        ..Default::default()
    };
    let list = &v["rate_limits"]["limits"];
    if !list.is_array() && value_len(list) > 0 {
        return None;
    }
    for l in rows(list) {
        let mut name = match text_at(l, "kind") {
            "session" => mark!("5 hours"),
            "weekly_all" => mark!("Week"),
            kind => kind,
        };
        let model = &l["scope"]["model"];
        let display = text_at(model, "display_name");
        if !display.is_empty() {
            name = display
        }
        r.limits.push(Limit {
            name: name.into(),
            model: text_at(model, "id").into(),
            active: flag_at(l, "is_active"),
            scope: text_at(l, "scope_key").into(),
            used: count_at(l, "percent")?.min(100),
            reset: reset_time(text_at(l, "resets_at")),
            ..Default::default()
        });
    }
    Some(r)
}

/// What Claude names the parts of a context.
pub const CONTEXT_PARTS: [&str; 7] = [
    mark!("System prompt"),
    mark!("System tools"),
    mark!("MCP tools"),
    mark!("Custom agents"),
    mark!("Memory files"),
    mark!("Skills"),
    mark!("Messages"),
];

pub(crate) fn claude_context(v: &Value) -> Option<Reading> {
    let mut c = Context {
        used: count_at(v, "totalTokens")?,
        size: count_at(v, "maxTokens")?,
        ..Default::default()
    };
    if c.size == 0 {
        return None;
    }
    for row in rows(&v["categories"]) {
        let tokens = count_at(row, "tokens").unwrap_or_default();
        if text_at(row, "kind") == "used" && tokens > 0 {
            c.categories.push(Category {
                name: text_at(row, "name").into(),
                tokens,
            })
        }
    }
    let by_tokens = |item: &Category| std::cmp::Reverse(item.tokens);
    c.categories.sort_by_key(by_tokens);
    let sum = c
        .categories
        .iter()
        .fold(0u64, |n, item| n.saturating_add(item.tokens));
    if c.categories.len() > 8 || sum < c.used && !c.categories.is_empty() {
        c.categories.truncate(7);
        let rest = c
            .categories
            .iter()
            .fold(c.used, |n, item| n.saturating_sub(item.tokens));
        if rest > 0 {
            c.categories.push(Category {
                name: mark!("Other").into(),
                tokens: rest,
            })
        }
        c.categories.sort_by_key(by_tokens);
    }
    Some(Reading {
        context: Some(c),
        ..Default::default()
    })
}

pub(crate) fn claude_rate(v: &Value) -> Option<Reading> {
    let info = v.get("rate_limit_info")?;
    let kind = text_at(info, "rateLimitType");
    let name = match kind {
        "five_hour" => mark!("5 hours"),
        "seven_day" => mark!("Week"),
        "seven_day_opus" => "Opus",
        "seven_day_sonnet" => "Sonnet",
        "" => return None,
        _ => kind,
    };
    let used = (info["utilization"].as_f64()?.clamp(0.0, 1.0) * 100.0).round() as u64;
    let scope = if matches!(kind, "seven_day_opus" | "seven_day_sonnet") {
        name
    } else {
        ""
    };
    Some(Reading {
        limits: vec![Limit {
            name: name.into(),
            used,
            scope: scope.into(),
            active: true,
            reset: count_at(info, "resetsAt").unwrap_or_default() as i64,
            ..Default::default()
        }],
        ..Default::default()
    })
}

pub(crate) fn claude_result(v: &Value, out: &mut Vec<Event>) {
    let mut r = Reading {
        cost: dollars(v, "total_cost_usd"),
        session: text_at(v, "session_id").into(),
        ..Default::default()
    };
    let usage = &v["usage"];
    if let Some(mut tokens) = count_at(usage, "input_tokens") {
        for field in ["output_tokens", "cache_creation_input_tokens"] {
            tokens = tokens.saturating_add(count_at(usage, field).unwrap_or_default())
        }
        r.fresh = tokens;
        tokens =
            tokens.saturating_add(count_at(usage, "cache_read_input_tokens").unwrap_or_default());
        r.context = Some(Context {
            tokens: Some(tokens),
            ..Default::default()
        });
    }
    if r.cost.is_some() || r.context.is_some() {
        out.push(Event::Meter(r))
    }
}

fn selected_model<'a>(options: &'a Value, field: &str, current: &str) -> Option<&'a str> {
    for item in rows(options) {
        if text_at(item, field) == current {
            return Some(text_at(item, "name"));
        }
        if let Some(group) = item.get("options")
            && let Some(name) = selected_model(group, field, current)
        {
            return Some(name);
        }
    }
    None
}

pub(crate) fn acp_model_usage(v: &Value, job: &Job, out: &mut Vec<Event>) {
    if job.seat.agent != Agent::Antigravity {
        return;
    }
    let mut report = |model: &str, list: &Value, field: &str, legacy: bool| {
        let model = if agy_group(model).is_empty() {
            selected_model(list, field, model).unwrap_or(model)
        } else {
            model
        };
        if !legacy || !model.is_empty() {
            out.push(Event::Meter(Reading {
                context: Some(Context {
                    model: model.into(),
                    ..Default::default()
                }),
                ..Default::default()
            }))
        }
    };
    if let Some(models) = v.get("models") {
        report(
            text_at(models, "currentModelId"),
            &models["availableModels"],
            "modelId",
            true,
        )
    }
    for option in rows(&v["configOptions"]) {
        let model = text_at(option, "currentValue");
        if text_at(option, "category") == "model" && !model.is_empty() {
            report(model, &option["options"], "value", false)
        }
    }
}

pub(crate) fn acp_usage(v: &Value, agent: Agent, session: &str) -> Option<Reading> {
    let used = count_at(v, "used")?;
    let mut c = Context {
        used,
        size: count_at(v, "size")?,
        tokens: Some(used),
        ..Default::default()
    };
    let mut r = Reading {
        session: session.into(),
        ..Default::default()
    };
    if agent == Agent::WorkBuddy {
        c.session = session.into()
    }
    let cost = &v["cost"];
    if text_at(cost, "currency") == "USD" {
        r.cost = dollars(cost, "amount");
        r.billing = Billing::Metered;
    } else if agent == Agent::WorkBuddy
        && cost["currency"].as_str() == Some("")
        && cost["amount"].as_f64().is_some()
    {
        c.credits = encode(&cost["amount"])
    }
    r.context = Some(c);
    Some(r)
}

pub(crate) fn agy_usage(text: &str) -> Option<Reading> {
    let mut r = Reading {
        billing: Billing::Subscription,
        ..Default::default()
    };
    for line in text.lines() {
        let mut fields = line.split('\t');
        let (Some(group), Some(name), Some(percent)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some(left) = percent
            .strip_suffix('%')
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n <= 100)
        else {
            continue;
        };
        let name = match name {
            "Weekly Limit Remaining" => mark!("Week"),
            "Five Hour Limit Remaining" => mark!("5 hours"),
            _ => name,
        };
        r.limits.push(Limit {
            group: group.into(),
            name: name.into(),
            used: 100 - left,
            reset: reset_time(fields.next().unwrap_or_default()),
            ..Default::default()
        });
    }
    (!r.limits.is_empty()).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_use_leaves_the_share_of_the_window_that_is_to_come() {
        let limit = |name: &str, reset| Limit {
            name: name.into(),
            used: 1,
            reset,
            ..Limit::default()
        };
        assert_eq!(limit("5 hours", 10_000).pace(1_000_000), Some(0.5));
        let unused = Limit {
            used: 0,
            ..limit("5 hours", 10_000)
        };
        assert_eq!(unused.pace(1_000_000), None);
        assert_eq!(limit("5 hours", 20_000).pace(1_000_000), None);
        assert_eq!(limit("5 hours", 1_000).pace(1_000_000), None);
        assert_eq!(limit("5 hours", 0).pace(1_000_000), None);
        assert_eq!(limit("Credits", 10_000).pace(1_000_000), None);
    }
}
