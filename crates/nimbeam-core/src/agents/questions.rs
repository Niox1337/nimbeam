use crate::pi::pi_cancelled;
use crate::*;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct OptionRow {
    pub label: String,
    pub(crate) value: String,
    pub description: String,
    /// What the option would lead to, as plain text.
    pub preview: String,
}

/// The draft belongs to the request until it is answered or withdrawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enquiry {
    pub id: String,
    pub header: String,
    pub text: String,
    pub multiple: bool,
    pub custom: bool,
    /// The answer may have several lines.
    pub lines: bool,
    pub options: Vec<OptionRow>,
    pub selected: Vec<usize>,
    /// The text the answer begins with.
    pub given: String,
    pub own: String,
    pub kind: String,
    pub required: bool,
    pub(crate) valid: bool,
    pub(crate) bounds: serde_json::Value,
}

impl Default for Enquiry {
    fn default() -> Self {
        Self {
            id: Default::default(),
            header: Default::default(),
            text: Default::default(),
            multiple: Default::default(),
            custom: true,
            lines: Default::default(),
            options: Default::default(),
            selected: Default::default(),
            given: Default::default(),
            own: Default::default(),
            kind: Default::default(),
            required: true,
            valid: Default::default(),
            bounds: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Copy, Hash)]
pub enum FormAction {
    Accept,
    Decline,
    Cancel,
}

pub(crate) fn flag_at(v: &Value, key: &str) -> bool {
    v[key].as_bool() == Some(true)
}

pub(crate) fn enquiries(input: &Value, agent: Agent) -> Vec<Enquiry> {
    let mut questions = Vec::<Enquiry>::new();
    for item in rows(&input["questions"]) {
        let text = text_at(item, "question");
        let id = if agent == Agent::Claude {
            text
        } else {
            text_at(item, "id")
        };
        if id.is_empty() || questions.iter().any(|q| q.id == id) {
            return vec![];
        }
        let options: Vec<_> = rows(&item["options"])
            .iter()
            .map(|option| OptionRow {
                label: text_at(option, "label").into(),
                description: text_at(option, "description").into(),
                preview: text_at(option, "preview").into(),
                ..Default::default()
            })
            .collect();
        let custom = agent == Agent::Claude || options.is_empty() || flag_at(item, "isOther");
        questions.push(Enquiry {
            id: id.into(),
            header: text_at(item, "header").into(),
            text: text.into(),
            multiple: agent == Agent::Claude && flag_at(item, "multiSelect"),
            custom,
            options,
            ..Default::default()
        });
    }
    questions
}

pub(crate) fn pi_question(v: &Value, id: &str) -> Event {
    let options = rows(&v["options"])
        .iter()
        .filter_map(Value::as_str)
        .map(|label| OptionRow {
            label: label.into(),
            ..Default::default()
        })
        .collect();
    let lines = text_at(v, "method") == "editor";
    let q = Enquiry {
        id: id.into(),
        text: text_at(v, "title").into(),
        custom: lines || text_at(v, "method") == "input",
        lines,
        given: text_at(v, "prefill").into(),
        own: text_at(v, "prefill").into(),
        options,
        ..Default::default()
    };
    Event::Ask(Ask {
        id: id.into(),
        tool: "Pi".into(),
        timeout: v["timeout"].as_u64().unwrap_or(0),
        questions: vec![q],
        ..Default::default()
    })
}

impl Ask {
    /// Whether choosing an option answers the whole request.
    pub fn takes_one_choice(&self) -> bool {
        matches!(&self.questions[..], [q] if !q.multiple && !q.options.is_empty())
    }
}

impl Enquiry {
    pub fn is_blank(&self) -> bool {
        self.selected.is_empty() && self.own.trim().is_empty()
    }

    /// The labels of the chosen options and the text of the user.
    fn values(&self) -> Option<Vec<&str>> {
        if !self.ready() {
            return None;
        }
        let labels = self.selected.iter();
        let labels = labels.map(|&i| Some(self.options.get(i)?.label.as_str()));
        let mut values = labels.collect::<Option<Vec<_>>>()?;
        if !self.own.trim().is_empty() {
            values.push(&self.own)
        }
        Some(values)
    }

    pub fn choose(&mut self, at: usize) {
        if at >= self.options.len() {
            return;
        }
        if self.selected.contains(&at) {
            self.selected.retain(|&i| i != at)
        } else {
            if !self.multiple {
                self.selected.clear();
                self.own.clear()
            }
            self.selected.push(at);
        }
        if !self.kind.is_empty() {
            self.valid = form_value(self).is_some()
        }
    }

    pub fn write(&mut self, text: String) {
        if !self.custom {
            return;
        }
        if !self.multiple && !text.trim().is_empty() {
            self.selected.clear()
        }
        self.own = text;
        if !self.kind.is_empty() {
            self.valid = form_value(self).is_some()
        }
    }

    pub fn ready(&self) -> bool {
        if !self.kind.is_empty() {
            self.valid
        } else {
            !self.is_blank()
        }
    }
}

fn question_line(agent: Agent, ask: &Ask) -> Option<String> {
    if ask.form {
        return form_accept(ask);
    }
    let mut answers = serde_json::Map::new();
    for q in &ask.questions {
        let values = q.values()?;
        if agent == Agent::Pi {
            return Some(format!(
                "{{\"type\":\"extension_ui_response\",\"id\":{},\"value\":{}}}\n",
                encode(&ask.id),
                encode(values.first()?)
            ));
        }
        let value = if agent == Agent::Claude {
            Value::String(values.join(", "))
        } else {
            serde_json::json!({"answers":values})
        };
        answers.insert(q.id.clone(), value);
    }
    if answers.is_empty() {
        return None;
    }
    if agent == Agent::Codex {
        return Some(format!(
            "{{\"id\":{},\"result\":{{\"answers\":{}}}}}\n",
            ask.id,
            encode(&answers)
        ));
    }
    if agent != Agent::Claude {
        return None;
    }
    let mut updated = match serde_json::from_str(&ask.input).ok()? {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    updated.shift_remove("answers");
    updated.insert("answers".into(), Value::Object(answers));
    Some(claude_reply(
        Ask {
            id: ask.id.clone(),
            input: encode(&updated),
            ..Default::default()
        },
        Answer::Allow,
    ))
}

impl Stage {
    pub fn respond(&mut self, seat: Seat, id: &str, action: FormAction) -> bool {
        let Some(k) = self.question(seat.thread) else {
            return false;
        };
        let question = &self.questions[k];
        let ask = &question.ask;
        if question.seat != seat || ask.id != id {
            return false;
        }
        if ask.service {
            let values = ask.questions.first().and_then(Enquiry::values);
            let Some(values) = values.filter(|_| action == FormAction::Accept) else {
                return false;
            };
            self.service_answers
                .push((id.into(), Some(values.join("\n"))));
            self.questions.remove(k);
            return true;
        }
        let line = if action != FormAction::Accept {
            if question.cancels() {
                pi_cancelled(id)
            } else if ask.form {
                let word = match action {
                    FormAction::Cancel => "cancel",
                    _ => "decline",
                };
                form_reply(id, word, "")
            } else {
                return false;
            }
        } else if let Some(line) = question_line(seat.agent, ask) {
            line
        } else {
            return false;
        };
        self.deliveries.push(Delivery { seat, line });
        self.questions.remove(k);
        true
    }
}
