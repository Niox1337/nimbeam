use crate::pi::pi_cancelled;
use crate::*;
use serde_json::Value;
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct OptionRow {
    pub label: String,
    pub(crate) value: String,
    pub description: String,
    /// What the option would lead to, as plain text.
    pub preview: String,
}

/// The place of a picture in a text and its link. Only Markdown, a whole path and a text that is
/// nothing but a file name count.
fn picture_in(text: &str) -> Option<(std::ops::Range<usize>, &str)> {
    let is_picture = |link: &str| media(link) == Some(Media::Picture);
    for (start, _) in text.match_indices("![") {
        let rest = &text[start..];
        if let Some(open) = rest.find("](")
            && let Some(close) = rest[open..].find(')')
        {
            let link = rest[open + 2..open + close].trim_matches(['<', '>', ' ']);
            if is_picture(link) {
                return Some((start..start + open + close + 1, link));
            }
        }
    }
    let full = |path: &str| {
        let drive =
            matches!(path.as_bytes(), [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic());
        let starts = ["/", "./", "../", "file:///"];
        drive || starts.iter().any(|start| path.starts_with(start))
    };
    let whole = text.trim().trim_matches('`');
    let one = !whole.contains(char::is_whitespace);
    let spaced = full(whole) && !whole.contains('\n') && !whole.contains(" /");
    if is_picture(whole) && (one || spaced) {
        return Some((0..text.len(), whole));
    }
    let around = |c: char| c.is_whitespace() || "`()\"'<>,，。（）：".contains(c);
    text.split(around).find_map(|word| {
        let at = word.as_ptr() as usize - text.as_ptr() as usize;
        (full(word) && is_picture(word)).then_some((at..at + word.len(), word))
    })
}

impl OptionRow {
    /// The link of the picture that the option names.
    pub fn picture(&self) -> Option<&str> {
        let texts = [&self.preview, &self.description, &self.label];
        texts.into_iter().find_map(|t| Some(picture_in(t)?.1))
    }

    /// The label without the link of a picture, or the name of the file when nothing else is left.
    pub fn name(&self) -> Cow<'_, str> {
        let name = without_picture(&self.label);
        match picture_in(&self.label) {
            Some((_, link)) if name.is_empty() => {
                link.rsplit(['/', '\\']).next().unwrap_or(link).into()
            }
            _ => name,
        }
    }
}

/// A text of an option without the link of its picture.
pub fn without_picture(text: &str) -> Cow<'_, str> {
    let Some((place, _)) = picture_in(text) else {
        return text.into();
    };
    let (before, after) = (&text[..place.start], &text[place.end..]);
    let edge = |c: char| c.is_whitespace() || "`()（）:：".contains(c);
    let parts = [
        before.trim_end_matches(edge),
        after.trim_start_matches(edge),
    ];
    parts.join(" ").trim().to_owned().into()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_option_names_its_picture() {
        let option = |label: &str, description: &str, preview: &str| OptionRow {
            label: label.into(),
            description: description.into(),
            preview: preview.into(),
            ..Default::default()
        };
        let row = option("A", "Flat ![A](<out/a 1.png>) look", "");
        assert_eq!(row.picture(), Some("out/a 1.png"));
        assert_eq!(without_picture(&row.description), "Flat look");
        let row = option("深色（/tmp/a.png）", "", "");
        assert_eq!(row.picture(), Some("/tmp/a.png"));
        assert_eq!(without_picture(&row.label), "深色");
        assert_eq!(
            option("A", "", "shots/b.webp").picture(),
            Some("shots/b.webp")
        );
        assert_eq!(
            option("Update logo.svg", "See a.b/c.png", "x = 1").picture(),
            None
        );
        assert_eq!(option("/tmp/a b.png", "", "").name(), "a b.png");
        assert_eq!(without_picture("Keep it"), "Keep it");
    }
}
