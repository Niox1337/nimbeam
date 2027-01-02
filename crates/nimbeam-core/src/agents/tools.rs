use crate::*;
use nimbeam_locale::mark;
use serde_json::Value;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

/// How often a call may have the same result before the user hears of it.
pub const REPEATS: u32 = 5;

/// The words before the two spaces of a step that are translated where it is shown.
pub const STEP_VERBS: &[&str] = &[
    "Notice",
    "Warning",
    "Error",
    mark!("Read"),
    mark!("Edit"),
    mark!("Write"),
    mark!("Run"),
    mark!("Search"),
    mark!("Fetch"),
    mark!("Tool"),
    mark!("Agent"),
    mark!("Skill"),
    mark!("Ask"),
    mark!("Settings"),
    mark!("Computer"),
    mark!("Service"),
    mark!("Confirmed"),
    mark!("Cancelled"),
    mark!("Allowed once"),
];
/// The fixed steps of the app, which are translated where they are shown.
pub const STEP_TEXTS: &[&str] = &[
    mark!("Unsupported form declined."),
    mark!("Bypass mode was refused. Approving individual requests."),
    COMPACTED,
    mark!("Files restored"),
    mark!("Setting up the copy"),
    mark!("Copying the project"),
    mark!("Merging the changes"),
    mark!("Continued after interruption"),
    mark!("The prompt stayed in the queue."),
    TIME_LIMIT,
];
pub const COMPACTED: &str = mark!("Context compacted");
pub const TIME_LIMIT: &str = mark!("Stopped at the time limit");

/// A call and the updates that follow it share the agent's id.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Tool {
    pub id: String,
    pub label: String,
    pub parent: String,
    pub command: String,
    /// What the command does, in the words of the agent.
    pub about: String,
    pub output: String,
    pub code: Option<i64>,
    pub failed: bool,
    pub done: bool,
    pub pending: bool,
    pub unreported: bool,
    pub child: bool,
    pub result: String,
    pub diffs: Vec<ToolDiff>,
    pub(crate) turn: String,
    pub(crate) append: bool,
    pub(crate) replace_output: bool,
    pub(crate) breaks: u64,
}

impl Tool {
    /// The exit code of a command that failed.
    pub fn bad_code(&self) -> Option<i64> {
        self.code.filter(|&code| code != 0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ToolDiff {
    pub path: String,
    pub before: String,
    pub after: String,
}

impl ToolDiff {
    /// The lines before and after, with the number of equal lines at the start and at the end.
    pub fn lines(&self) -> (Vec<&str>, Vec<&str>, usize, usize) {
        fn split(text: &str) -> Vec<&str> {
            if text.is_empty() {
                vec![]
            } else {
                text.split('\n').collect()
            }
        }
        let (old, new) = (split(&self.before), split(&self.after));
        let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let rest = old.len().min(new.len()) - head;
        let tail = old.iter().rev().zip(new.iter().rev());
        let tail = tail.take(rest).take_while(|(a, b)| a == b).count();
        (old, new, head, tail)
    }

    /// Leaves out the equal lines at both ends.
    fn trim(&mut self) {
        let (old, new, head, tail) = self.lines();
        let (old, new) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
        // An empty line alone would read as no line.
        if head + tail > 0 && old != [""] && new != [""] {
            (self.before, self.after) = (old.join("\n"), new.join("\n"))
        }
    }
}

/// The index is local to a run. Outputs and diffs stay out of the stored thread.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ToolLog {
    pub(crate) calls: HashMap<String, usize>,
    /// How often calls of this turn had the same result since the last edit.
    results: HashMap<u64, u32>,
    repeated: bool,
    pub details: HashMap<usize, Tool>,
}

/// Child calls may arrive while the parent is streaming a reply, and a notice may follow it.
pub(crate) fn reply_end(t: &Thread) -> usize {
    t.entries
        .iter()
        .rposition(|e| e.parent.is_none() && !e.child && e.kind != EntryKind::Step)
        .map_or(0, |i| i + 1)
}

pub(crate) fn tool_start(call: Tool) -> Event {
    if !call.id.is_empty() {
        Event::Tool(call)
    } else if call.parent.is_empty() && !call.label.is_empty() {
        Event::Step(call.label)
    } else {
        Event::Ignored
    }
}

fn tail_start(text: &str) -> usize {
    let start = text.ceil_char_boundary(text.len().saturating_sub(16384));
    let last = text.strip_suffix('\n').unwrap_or(text);
    last.get(start..)
        .and_then(|s| s.rmatch_indices('\n').nth(199))
        .map_or(start, |(i, _)| start + i + 1)
}

pub(crate) fn output_tail(text: &str) -> String {
    text[tail_start(text)..].into()
}

fn breaks(text: &str) -> u64 {
    text.bytes().filter(|b| *b == b'\n').count() as u64
}

fn append_output(call: &mut Tool, delta: &str) {
    if delta.len() >= 16384 {
        call.output = output_tail(delta);
        call.breaks = breaks(&call.output);
        return;
    }
    call.output.push_str(delta);
    call.breaks += breaks(delta);
    let limit = if call.output.ends_with('\n') {
        200
    } else {
        199
    };
    if call.breaks > limit || call.output.len() > 16384 {
        call.output.drain(..tail_start(&call.output));
        call.breaks = breaks(&call.output);
    }
}

pub(crate) fn tool_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return output_tail(text);
    }
    let mut call = Tool::default();
    let mut first = true;
    for block in rows(content) {
        let text = match text_at(block, "type") {
            "text" | "inputText" => text_at(block, "text"),
            "content" if text_at(&block["content"], "type") == "text" => {
                text_at(&block["content"], "text")
            }
            _ => match media_text(block) {
                Some(media) => &media.clone(),
                // Diffs and terminals are shown apart, and the data of a picture is no text.
                None => match text_at(block, "type") {
                    "" | "diff" | "terminal" | "content" | "image" | "audio" | "video" => continue,
                    _ => &codex_raw(block),
                },
            },
        };
        if first && text.starts_with(SCREEN) {
            return String::new();
        }
        if !first {
            append_output(&mut call, "\n")
        }
        first = false;
        append_output(&mut call, text);
    }
    call.output
}

fn tool_address(agent: Agent, id: &str, parent: &str, child: bool) -> String {
    if agent == Agent::Claude {
        id.into()
    } else if child {
        format!("agent:{id}")
    } else {
        format!("{}:{parent}{id}", parent.len())
    }
}

impl ToolLog {
    /// The bytes of the text it keeps.
    pub fn size(&self) -> usize {
        let diffs = |d: &ToolDiff| d.before.len() + d.after.len();
        let call = |c: &Tool| {
            c.command.len()
                + c.output.len()
                + c.result.len()
                + c.diffs.iter().map(diffs).sum::<usize>()
        };
        self.details.values().map(call).sum()
    }
    /// Whether every call of this turn has ended.
    pub(crate) fn is_idle(&self) -> bool {
        let mut calls = self.calls.values().filter_map(|e| self.details.get(e));
        calls.all(|call| call.done)
    }

    /// Counts the result of a call that has ended. Returns whether the user should hear of it,
    /// which happens once in a turn.
    fn repeats(&mut self, label: &str, call: &Tool) -> bool {
        let verb = label.split("  ").next().unwrap_or_default();
        if !call.diffs.is_empty() || matches!(verb, "Edit" | "Write") {
            self.results.clear();
            return false;
        }
        let reads = matches!(verb, "Read" | "Search" | "Fetch" | "Run");
        if self.repeated || !reads || call.output.is_empty() {
            return false;
        }
        let mut hash = DefaultHasher::new();
        (label, &call.command, &call.output).hash(&mut hash);
        let count = self.results.entry(hash.finish()).or_default();
        *count += 1;
        self.repeated = *count == REPEATS;
        self.repeated
    }

    /// Takes in a call or an update of one. Returns the text of a call that only repeats itself.
    fn record(&mut self, t: &mut Thread, agent: Agent, mut call: Tool) -> Option<String> {
        if call.id.is_empty() {
            return None;
        }
        call.diffs.iter_mut().for_each(ToolDiff::trim);
        let address = tool_address(agent, &call.id, &call.parent, call.child);
        let e = if let Some(&at) = self.calls.get(&address) {
            at
        } else {
            if call.label.is_empty() || call.append {
                return None;
            }
            let parent = self
                .calls
                .get(&tool_address(agent, &call.parent, "", true))
                .copied();
            if !call.parent.is_empty() && parent.is_none() {
                return None;
            }
            let e = t.entries.len();
            if parent.is_none() && !call.child {
                t.close_reply()
            }
            t.push(
                EntryKind::Step,
                agent,
                crate::remote::inside(&t.folder, &call.label),
            );
            let entry = t.entries.get_mut(e)?;
            entry.parent = parent;
            entry.child = call.child;
            entry.about.clone_from(&call.about);
            self.calls.insert(address, e);
            e
        };
        let entry = t.entries.get_mut(e)?;
        if let Some(old) = self.details.get_mut(&e) {
            if old.turn != call.turn {
                return None;
            }
            if call.append {
                if !old.done && (call.child || !old.command.is_empty()) {
                    append_output(old, &call.output);
                    entry.rev = entry.rev.saturating_add(1);
                }
                return None;
            }
            if !call.label.is_empty() && !call.label.ends_with("  ") {
                entry.text = crate::remote::inside(&t.folder, &call.label)
            }
            if call.command.is_empty() {
                call.command = std::mem::take(&mut old.command)
            }
            if !call.about.is_empty() {
                entry.about.clone_from(&call.about)
            }
            if !call.replace_output && call.output.is_empty() {
                call.output = std::mem::take(&mut old.output)
            }
            if call.diffs.is_empty() {
                call.diffs = std::mem::take(&mut old.diffs)
            }
            if old.child {
                call.child = true;
                if old.done
                    && (call.unreported
                        || call.label.is_empty()
                        || call.done && !call.failed && call.result.is_empty())
                {
                    call.done = true;
                    call.unreported = false;
                    call.failed = old.failed;
                    call.result = std::mem::take(&mut old.result);
                }
            }
            entry.rev = entry.rev.saturating_add(1);
        }
        entry.failed = call.failed || call.bad_code().is_some();
        entry.exit_code = call.bad_code();
        if !call.done {
            call.breaks = breaks(&call.output)
        }
        call.label = String::new();
        call.parent = String::new();
        let ends = call.done && self.details.get(&e).is_none_or(|old| !old.done);
        let repeats = ends && !call.child && self.repeats(&entry.text, &call);
        self.details.insert(e, call);
        repeats.then(|| entry.text.clone())
    }
}

pub(crate) fn record_tool(g: &mut Stage, i: usize, seat: Seat, call: Tool) {
    if let Some(t) = g.threads.get_mut(i) {
        let log = g.tools.entry(seat.thread).or_default();
        if let Some(text) = log.record(t, seat.agent, call) {
            g.repeats.insert(seat.thread, text);
            g.news.push((seat.thread, News::Repeats))
        }
    }
}

pub(crate) fn finish_tools(g: &mut Stage, i: usize, failed: bool) {
    let Some(t) = g.threads.get_mut(i) else {
        return;
    };
    let Some(log) = g.tools.get_mut(&t.id) else {
        return;
    };
    for e in log.calls.values() {
        let Some(call) = log.details.get_mut(e) else {
            continue;
        };
        if !call.done
            && let Some(entry) = t.entries.get_mut(*e)
        {
            if failed && !call.child {
                entry.failed = true
            }
            entry.rev = entry.rev.saturating_add(1);
        }
        call.pending = false;
        call.done = true;
    }
    log.calls.clear();
    log.results.clear();
    log.repeated = false;
}

/// What an agent says a command does.
fn about(input: &Value) -> String {
    if acp_words(input).is_empty() {
        return String::new();
    }
    let words = ["description", "toolAction", "toolSummary"].map(|field| text_at(input, field));
    let words = words.into_iter().find(|words| !words.trim().is_empty());
    headline(words.unwrap_or_default(), 120)
}

pub(crate) fn claude_call(block: &Value, parent: &str, job: &mut Job) -> Event {
    let input = &block["input"];
    let mut call = Tool {
        id: text_at(block, "id").into(),
        parent: parent.into(),
        label: claude_step(block),
        child: matches!(text_at(block, "name"), "Agent" | "Task"),
        command: text_at(input, "command").into(),
        about: about(input),
        diffs: claude_diff(text_at(block, "name"), input)
            .into_iter()
            .collect(),
        ..Default::default()
    };
    if call.child {
        for field in ["name", "subagent_type", "description"] {
            let name = text_at(input, field);
            if !name.is_empty() {
                call.label = format!("{}  {}", mark!("Agent"), headline(name, 120));
                break;
            }
        }
    }
    let mut skill = String::new();
    if text_at(block, "name") == "Skill" {
        skill = headline(text_at(input, "skill"), 120)
    }
    if !skill.is_empty() {
        call.label = format!("{}  {skill}", mark!("Skill"))
    }
    if !call.id.is_empty() {
        if call.child {
            let name = call.label.strip_prefix("Agent  ").unwrap_or(&call.label);
            job.children.insert(call.id.clone(), name.into());
        } else if !parent.is_empty() {
            job.children
                .insert(call.id.clone(), child_name(job, parent));
        } else if !skill.is_empty() {
            job.children.insert(call.id.clone(), skill);
        }
    }
    tool_start(call)
}

pub(crate) fn claude_outputs(v: &Value, out: &mut Vec<Event>) {
    for block in rows(&v["message"]["content"]) {
        if text_at(block, "type") != "tool_result" {
            continue;
        }
        let mut call = Tool {
            id: text_at(block, "tool_use_id").into(),
            done: true,
            failed: flag_at(block, "is_error"),
            ..Default::default()
        };
        let result = &block["content"];
        if call.failed
            && let Some(text) = result.as_str()
            && let Some(rest) = text.strip_prefix("Exit code ")
        {
            let (code, body) = rest.split_once('\n').unwrap_or((rest, ""));
            call.code = code.trim().parse().ok();
            call.output = output_tail(if call.bad_code().is_none() {
                text
            } else {
                body
            });
        } else {
            call.code = (!call.failed).then_some(0);
            call.output = tool_text(result)
        }
        out.push(Event::Tool(call));
    }
}

fn exit_code(value: &Value, field: &str) -> Option<i64> {
    value[field].as_i64()
}

/// The exit code and the output of a command that Antigravity reports in one text.
fn told_exit(value: &Value) -> Option<(i64, String)> {
    let blocks = rows(value).iter();
    let texts: Vec<_> = blocks.map(|b| text_at(&b["content"], "text")).collect();
    let text = value.as_str().map_or_else(|| texts.join("\n"), Into::into);
    let (code, body) = text
        .strip_prefix("Command exited with code ")?
        .split_once('.')?;
    let body = body.trim_start_matches('\n');
    let body = body.strip_prefix("Command output:\n").unwrap_or(body);
    Some((code.parse().ok()?, output_tail(body)))
}

/// The tools of Pi itself, whose details only repeat or measure the text.
const PI_TOOLS: &[&str] = &[
    "bash",
    "powershell",
    "read",
    "write",
    "edit",
    "grep",
    "find",
    "ls",
    "codemode",
    "tool_search",
];

/// Adds what a tool of an extension returns beside its text. Long details end early, so the text stays.
fn add_details(output: &mut String, details: &Value) {
    let empty = match details {
        Value::Null => true,
        Value::Object(fields) => fields.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    };
    if empty || serde_json::from_str::<Value>(output).is_ok_and(|shown| shown == *details) {
        return;
    }
    let text = codex_raw(details);
    let room = 16000_usize.saturating_sub(output.len());
    let lines = 190_usize.saturating_sub(output.lines().count());
    let part = &text[..text.floor_char_boundary(room)];
    let end = part
        .match_indices('\n')
        .nth(lines)
        .map_or(part.len(), |(i, _)| i);
    if end == 0 || lines == 0 {
        return;
    }
    if !output.is_empty() {
        output.push_str("\n\n")
    }
    output.push_str(&part[..end]);
    if end < text.len() {
        output.push_str("\n…")
    }
}

pub(crate) fn pi_output(v: &Value, done: bool) -> Event {
    let result = &v[if done { "result" } else { "partialResult" }];
    let mut output = tool_text(&result["content"]);
    if done && !PI_TOOLS.contains(&text_at(v, "toolName")) {
        add_details(&mut output, &result["details"])
    }
    Event::Tool(Tool {
        id: text_at(v, "toolCallId").into(),
        done,
        failed: flag_at(v, "isError"),
        output,
        code: exit_code(&result["structuredContent"], "exit_code"),
        ..Default::default()
    })
}

fn codex_command(item: &Value, done: bool, turn: &str) -> Event {
    let command = text_at(item, "command");
    let label = if command.is_empty() {
        String::new()
    } else {
        format!("{}  {}", mark!("Run"), headline(shell_body(command), 120))
    };
    tool_start(Tool {
        id: text_at(item, "id").into(),
        label,
        command: command.into(),
        done,
        failed: matches!(text_at(item, "status"), "failed" | "declined"),
        code: exit_code(item, "exitCode"),
        turn: turn.into(),
        output: output_tail(text_at(item, "aggregatedOutput")),
        replace_output: done && item["aggregatedOutput"].is_string(),
        ..Default::default()
    })
}

fn codex_tool(item: &Value, done: bool) -> Event {
    let mut call = Tool {
        id: text_at(item, "id").into(),
        label: service_step(
            &format!("{}.{}", text_at(item, "server"), text_at(item, "tool")),
            &item["arguments"],
        )
        .unwrap_or_else(|| text_at(item, "tool").into()),
        done,
        failed: text_at(item, "status") == "failed",
        ..Default::default()
    };
    if text_at(item, "type") == "webSearch" {
        call.label = format!(
            "{}  {}",
            mark!("Search"),
            headline(text_at(item, "query"), 120)
        );
        if value_len(&item["results"]) > 0 {
            call.output = output_tail(&encode(&item["results"]))
        }
    } else if !item["error"].is_null() {
        call.output = output_tail(text_at(&item["error"], "message"))
    } else if let Some(content) = item["result"]
        .get("content")
        .or_else(|| item.get("contentItems"))
    {
        call.output = tool_text(content)
    }
    tool_start(call)
}

pub(crate) fn acp_activity(call: &Value, parent: &str) -> Event {
    let status = text_at(call, "status");
    let content = &call["content"];
    let mut tool = Tool {
        id: text_at(call, "toolCallId").into(),
        label: acp_step(call),
        parent: parent.into(),
        pending: matches!(status, "" | "pending"),
        unreported: !matches!(
            status,
            "" | "pending" | "in_progress" | "completed" | "failed"
        ),
        failed: status == "failed",
        done: matches!(status, "completed" | "failed"),
        command: acp_words(&call["rawInput"]).into_owned(),
        about: about(&call["rawInput"]),
        output: tool_text(content),
        ..Default::default()
    };
    if tool.done {
        for block in rows(content) {
            let path = text_at(block, "path");
            if text_at(block, "type") != "diff" || path.is_empty() {
                continue;
            }
            let Some(after) = block["newText"].as_str() else {
                continue;
            };
            if !block["oldText"].is_null() && !block["oldText"].is_string() {
                continue;
            }
            tool.diffs.push(ToolDiff {
                path: path.into(),
                before: text_at(block, "oldText").into(),
                after: after.into(),
            });
        }
    }
    let raw = &call["rawOutput"];
    if !raw.is_null() {
        if tool.output.is_empty() {
            tool.output = if raw.is_string() {
                tool_text(raw)
            } else {
                output_tail(&encode(raw))
            }
        }
        tool.code = exit_code(raw, "exitCode");
    }
    if text_at(call, "kind") == "execute"
        && let Some((code, body)) = told_exit(content).or_else(|| told_exit(raw))
    {
        tool.code = Some(code);
        tool.output = body;
    }
    tool_start(tool)
}

pub(crate) fn codex_activity(method: &str, params: &mut Value, job: &mut Job) -> Vec<Event> {
    let thread = text_at(params, "threadId");
    let parent = if thread == job.session {
        String::new()
    } else {
        thread.into()
    };
    if method == "item/commandExecution/outputDelta" {
        let id = take_text(params, "itemId");
        let output = take_text(params, "delta");
        if id.is_empty() || output.is_empty() {
            return vec![];
        }
        return vec![Event::Tool(Tool {
            id,
            parent,
            turn: take_text(params, "turnId"),
            append: true,
            output,
            ..Default::default()
        })];
    }
    let Some(mut item) = params.get_mut("item").map(Value::take) else {
        return vec![];
    };
    let done = method == "item/completed";
    let mut calls = match text_at(&item, "type") {
        "commandExecution" => vec![codex_command(&item, done, text_at(params, "turnId"))],
        "fileChange" => codex_files(params, &item, job, done),
        "contextCompaction" if parent.is_empty() => return codex_compaction(&item, !done),
        "webSearch" | "mcpToolCall" | "dynamicToolCall" => vec![codex_tool(&item, done)],
        "collabAgentToolCall" | "subAgentActivity" => return codex_children(&item, job),
        "agentMessage" if done => {
            let text = take_text(&mut item, "text");
            return vec![if parent.is_empty() {
                Event::Message(text)
            } else {
                child_text(&parent, text, false)
            }];
        }
        "imageView" => vec![Event::Tool(Tool {
            id: take_text(&mut item, "id"),
            label: format!("{}  {}", mark!("Read"), text_at(&item, "path")),
            done,
            ..Default::default()
        })],
        "imageGeneration" if done && parent.is_empty() => {
            let path = text_at(&item, "savedPath");
            let block = if path.is_empty() {
                serde_json::json!({"type": "image", "mimeType": "image/png", "data": item["result"]})
            } else {
                serde_json::json!({"type": "resource_link", "uri": path, "name": "image"})
            };
            return media_text(&block).map(Event::Message).into_iter().collect();
        }
        _ => return vec![],
    };
    if !parent.is_empty() {
        calls.retain_mut(|event| {
            if let Event::Tool(call) = event {
                call.parent.clone_from(&parent);
                true
            } else {
                false
            }
        });
    }
    calls
}
