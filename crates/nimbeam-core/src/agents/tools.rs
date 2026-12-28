use crate::*;
use serde_json::Value;
use std::collections::HashMap;

/// A call and the updates that follow it share the agent's id.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Tool {
    pub id: String,
    pub label: String,
    pub parent: String,
    pub command: String,
    pub output: String,
    pub code: i64,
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

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ToolDiff {
    pub path: String,
    pub before: String,
    pub after: String,
}

/// The index is local to a run. Outputs and diffs stay out of the stored thread.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ToolLog {
    pub(crate) calls: HashMap<String, usize>,
    pub details: HashMap<usize, Tool>,
}

/// Child calls may arrive while the parent is streaming a reply.
pub(crate) fn reply_end(t: &Thread) -> usize {
    t.entries
        .iter()
        .rposition(|e| e.parent.is_none() && !e.child)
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

fn tool_text(content: &Value) -> String {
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
            _ => continue,
        };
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
    fn record(&mut self, t: &mut Thread, agent: Agent, mut call: Tool) {
        if call.id.is_empty() {
            return;
        }
        let address = tool_address(agent, &call.id, &call.parent, call.child);
        let e = if let Some(&at) = self.calls.get(&address) {
            at
        } else {
            if call.label.is_empty() || call.append {
                return;
            }
            let parent = self
                .calls
                .get(&tool_address(agent, &call.parent, "", true))
                .copied();
            if !call.parent.is_empty() && parent.is_none() {
                return;
            }
            let e = t.entries.len();
            if parent.is_none() && !call.child {
                t.close_reply()
            }
            t.push(
                EntryKind::Step,
                agent,
                call.label.replace(&format!("{}/", t.folder), ""),
            );
            let Some(entry) = t.entries.get_mut(e) else {
                return;
            };
            entry.parent = parent;
            entry.child = call.child;
            self.calls.insert(address, e);
            e
        };
        let Some(entry) = t.entries.get_mut(e) else {
            return;
        };
        if let Some(old) = self.details.get_mut(&e) {
            if old.turn != call.turn {
                return;
            }
            if call.append {
                if !old.done && (call.child || !old.command.is_empty()) {
                    append_output(old, &call.output);
                    entry.rev = entry.rev.saturating_add(1);
                }
                return;
            }
            if !call.label.is_empty() && !call.label.ends_with("  ") {
                entry.text = call.label.replace(&format!("{}/", t.folder), "")
            }
            if call.command.is_empty() {
                call.command = std::mem::take(&mut old.command)
            }
            if !call.replace_output && call.output.is_empty() {
                call.output = std::mem::take(&mut old.output)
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
        entry.failed = call.failed || call.code != 0;
        if agent == Agent::Codex {
            entry.exit_code = (call.code != 0).then_some(call.code)
        }
        if !call.done {
            call.breaks = breaks(&call.output)
        }
        call.label = String::new();
        call.parent = String::new();
        self.details.insert(e, call);
    }
}

pub(crate) fn record_tool(g: &mut Stage, i: usize, seat: Seat, call: Tool) {
    if let Some(t) = g.threads.get_mut(i) {
        g.tools
            .entry(seat.thread)
            .or_default()
            .record(t, seat.agent, call)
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
}

pub(crate) fn claude_call(block: &Value, parent: &str, job: &mut Job) -> Event {
    let input = &block["input"];
    let mut call = Tool {
        id: text_at(block, "id").into(),
        parent: parent.into(),
        label: claude_step(block),
        child: matches!(text_at(block, "name"), "Agent" | "Task"),
        command: text_at(input, "command").into(),
        ..Default::default()
    };
    if call.child {
        for field in ["name", "subagent_type", "description"] {
            let name = text_at(input, field);
            if !name.is_empty() {
                call.label = format!("Agent  {}", headline(name, 120));
                break;
            }
        }
    }
    if !call.id.is_empty() {
        if call.child {
            let name = call.label.strip_prefix("Agent  ").unwrap_or(&call.label);
            job.children.insert(call.id.clone(), name.into());
        } else if !parent.is_empty() {
            job.children
                .insert(call.id.clone(), child_name(job, parent));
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
            call.code = code.trim().parse().unwrap_or_default();
            call.output = output_tail(if call.code == 0 { text } else { body });
        } else {
            call.output = tool_text(result)
        }
        out.push(Event::Tool(call));
    }
}

fn exit_code(value: &Value, field: &str) -> i64 {
    value[field].as_i64().unwrap_or_default()
}

pub(crate) fn pi_output(v: &Value, done: bool) -> Event {
    let result = &v[if done { "result" } else { "partialResult" }];
    Event::Tool(Tool {
        id: text_at(v, "toolCallId").into(),
        done,
        failed: flag_at(v, "isError"),
        output: tool_text(&result["content"]),
        code: exit_code(&result["structuredContent"], "exit_code"),
        ..Default::default()
    })
}

fn codex_command(item: &Value, done: bool, turn: &str) -> Event {
    let command = text_at(item, "command");
    let label = if command.is_empty() {
        String::new()
    } else {
        format!("Run  {}", headline(shell_body(command), 120))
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
        call.label = format!("Search  {}", headline(text_at(item, "query"), 120));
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
