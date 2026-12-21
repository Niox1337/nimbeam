use crate::*;
use serde_json::{Deserializer, Map, Value};

/// Permission replies echo the supplied number tokens, including decimal places and exponents.
#[derive(Default)]
pub(super) struct Payload {
    pub compact: String,
    pub pretty: String,
    pub members: usize,
}

#[derive(Default)]
pub(super) struct Request {
    pub id: Option<String>,
    pub request_id: Option<String>,
    pub input: Option<Payload>,
    pub rules: Option<String>,
}

pub(super) fn decode_request(job: &mut Job, line: &str, out: &mut Vec<Event>) -> bool {
    let mut request = Request::default();
    let mut rest = space(line);
    let root = match job.seat.agent {
        Agent::Claude => "request",
        _ => "params",
    };
    let Some(v) = object(&mut rest, 0, &mut request, root, None) else {
        return false;
    };
    if !space(rest).is_empty() {
        return false;
    }
    match job.seat.agent {
        Agent::Claude if request.input.is_some() => {
            super::claude::decode_claude_request(v, job, out, request)
        }
        Agent::Codex
            if request.input.is_some() || request.id.is_some() || request.request_id.is_some() =>
        {
            super::codex::decode_codex_request(v, job, out, request)
        }
        _ if request.id.is_some() || request.request_id.is_some() => {
            super::acp::decode_acp_request(v, job, out, request)
        }
        _ => (job.seat.agent.profile().decode)(v, job, out),
    }
    true
}

fn space(s: &str) -> &str {
    s.trim_start_matches([' ', '\t', '\r', '\n'])
}

fn token<T: serde::de::DeserializeOwned>(rest: &mut &str) -> Option<T> {
    let mut stream = Deserializer::from_str(rest).into_iter::<T>();
    let v = stream.next()?.ok()?;
    *rest = rest.get(stream.byte_offset()..)?;
    Some(v)
}

struct Capture {
    data: Payload,
    depth: usize,
    duplicate: bool,
    pretty: bool,
}

impl Capture {
    fn new(depth: usize, pretty: bool) -> Self {
        Self {
            data: Payload::default(),
            depth,
            duplicate: false,
            pretty,
        }
    }

    fn push(&mut self, s: &str) {
        self.data.compact.push_str(s);
        if self.pretty {
            self.data.pretty.push_str(s)
        }
    }

    fn indent(&mut self, depth: usize) {
        if self.pretty {
            self.data.pretty.push('\n');
            self.data
                .pretty
                .extend(std::iter::repeat_n(' ', 2 * (depth - self.depth)));
        }
    }
}

fn member(
    rest: &mut &str,
    depth: usize,
    request: &mut Request,
    parent: &str,
    name: &str,
) -> Option<Value> {
    match (depth, parent, name) {
        (1, _, _) if name == parent => {
            request.input = None;
            request.rules = None;
            request.request_id = None;
            if rest.starts_with('{') {
                object(rest, depth, request, name, None)
            } else {
                token(rest)
            }
        }
        (1, "params", "id")
        | (2, "request", "input" | "permission_suggestions")
        | (2, "params", "permissions" | "requestedSchema" | "requestId") => {
            let mut capture = Capture::new(depth, matches!(name, "input" | "permissions"));
            let value = value(rest, depth, request, &mut capture)?;
            match name {
                "id" => request.id = Some(capture.data.compact),
                "requestId" => request.request_id = Some(capture.data.compact),
                "permission_suggestions" => request.rules = Some(capture.data.compact),
                "requestedSchema" if capture.duplicate => return Some(Value::Null),
                "requestedSchema" => {}
                _ => request.input = Some(capture.data),
            }
            Some(value)
        }
        _ => token(rest),
    }
}

fn object(
    rest: &mut &str,
    depth: usize,
    request: &mut Request,
    parent: &str,
    mut capture: Option<&mut Capture>,
) -> Option<Value> {
    *rest = space(rest.strip_prefix('{')?);
    let mut fields = Map::new();
    if let Some(c) = capture.as_deref_mut() {
        c.push("{")
    }
    if !rest.starts_with('}') {
        loop {
            let name: String = token(rest)?;
            *rest = space(space(rest).strip_prefix(':')?);
            let item = if let Some(c) = capture.as_deref_mut() {
                if depth == c.depth {
                    c.data.members += 1
                }
                c.indent(depth + 1);
                c.push(&encode(&name));
                c.push(":");
                if c.pretty {
                    c.data.pretty.push(' ')
                }
                value(rest, depth + 1, request, c)?
            } else {
                member(rest, depth + 1, request, parent, &name)?
            };
            if fields.insert(name, item).is_some()
                && let Some(c) = capture.as_deref_mut()
            {
                c.duplicate = true
            }
            *rest = space(rest);
            if rest.starts_with('}') {
                break;
            }
            *rest = space(rest.strip_prefix(',')?);
            if let Some(c) = capture.as_deref_mut() {
                c.push(",")
            }
        }
        if let Some(c) = capture.as_deref_mut() {
            c.indent(depth)
        }
    }
    *rest = rest.strip_prefix('}')?;
    if let Some(c) = capture {
        c.push("}")
    }
    Some(Value::Object(fields))
}

fn value(rest: &mut &str, depth: usize, request: &mut Request, c: &mut Capture) -> Option<Value> {
    if depth >= 128 {
        return None;
    }
    if rest.starts_with('{') {
        return object(rest, depth, request, "", Some(c));
    }
    if let Some(tail) = rest.strip_prefix('[') {
        *rest = space(tail);
        c.push("[");
        let mut values = Vec::new();
        if !rest.starts_with(']') {
            loop {
                c.indent(depth + 1);
                values.push(value(rest, depth + 1, request, c)?);
                *rest = space(rest);
                if rest.starts_with(']') {
                    break;
                }
                *rest = space(rest.strip_prefix(',')?);
                c.push(",");
            }
            c.indent(depth);
        }
        *rest = rest.strip_prefix(']')?;
        c.push("]");
        return Some(Value::Array(values));
    }
    let before = *rest;
    let item: Value = token(rest)?;
    if let Some(s) = item.as_str() {
        if let Some(raw) = before.get(..before.len() - rest.len())
            && !raw.contains('\\')
        {
            c.push(raw)
        } else {
            c.push(&encode(s))
        }
    } else {
        c.push(before.get(..before.len() - rest.len())?)
    }
    Some(item)
}
