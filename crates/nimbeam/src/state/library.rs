use super::*;
use nimbeam_core::Template;
use nimbeam_locale::t;

pub const TEMPLATE_NAME_CHARS: usize = 48;
const TEMPLATE_BYTES: usize = 32 << 10;
const INPUT: &str = "{input}";

pub enum LibraryMsg {
    Instructions(String),
    Store,
    Add(String),
    Edit(String),
    Name(String),
    Text(String),
    Save,
    Remove(String),
}

/// The saved prompt in the popup. `old` is its stored name, empty for a new one.
#[derive(Default)]
pub struct TemplateEdit {
    pub old: String,
    pub name: String,
    pub text: String,
    pub changed: bool,
    pub required: bool,
}

#[derive(Default)]
pub struct LibraryState {
    /// Instructions that are typed but not stored yet.
    pub typed: Option<String>,
    pub due_ns: u64,
    pub edit: Option<TemplateEdit>,
    pub removing: String,
}

impl TemplateEdit {
    pub fn problem(&self) -> &'static str {
        if self.text.len() > TEMPLATE_BYTES {
            t!("The text is too long")
        } else if self.required && self.text.trim().is_empty() {
            t!("Enter a prompt")
        } else {
            ""
        }
    }
}

pub fn update_library(s: &mut State, msg: LibraryMsg) {
    match msg {
        LibraryMsg::Instructions(mut text) => {
            text.truncate(text.floor_char_boundary(TEMPLATE_BYTES));
            s.library.typed = Some(text);
            s.library.due_ns = 0
        }
        LibraryMsg::Store => store_instructions(s),
        LibraryMsg::Add(text) => {
            open(
                s,
                TemplateEdit {
                    changed: !text.is_empty(),
                    text,
                    ..Default::default()
                },
            );
        }
        LibraryMsg::Edit(name) => {
            if let Some(t) = s.settings.templates.iter().find(|t| t.name == name) {
                let t = t.clone();
                open(
                    s,
                    TemplateEdit {
                        old: name,
                        name: t.name,
                        text: t.text,
                        changed: false,
                        required: false,
                    },
                )
            }
        }
        LibraryMsg::Name(name) => {
            if let Some(edit) = &mut s.library.edit {
                edit.name = name;
                edit.changed = true
            }
        }
        LibraryMsg::Text(text) => {
            if let Some(edit) = &mut s.library.edit {
                edit.text = text;
                edit.changed = true
            }
        }
        LibraryMsg::Save => save_template(s),
        LibraryMsg::Remove(name) => {
            s.library.removing = name;
            if s.settings.prefs.confirm_delete {
                preference(s, Preference::Ask(Confirmation::Template))
            } else {
                remove_template(s)
            }
        }
    }
}

fn open(s: &mut State, edit: TemplateEdit) {
    s.library.edit = Some(edit);
    s.focus(Focus::Menu("template_name"))
}

pub fn remove_template(s: &mut State) {
    let name = take(&mut s.library.removing);
    s.settings.templates.retain(|t| t.name != name);
    s.save_settings = true
}

fn save_template(s: &mut State) {
    let Some(edit) = &mut s.library.edit else {
        return;
    };
    let text = edit.text.replace("\r\n", "\n").trim().to_owned();
    if text.is_empty() {
        edit.required = true;
        return s.focus(Focus::Menu("template_text"));
    }
    if !edit.problem().is_empty() {
        return;
    }
    let list = &mut s.settings.templates;
    let at = list
        .iter()
        .position(|t| !edit.old.is_empty() && t.name == edit.old);
    let mut name = template_name(&edit.name);
    if name.is_empty() {
        let words: Vec<_> = text.split_whitespace().take(4).collect();
        name = template_name(&words.join(" "))
    }
    if name.is_empty() {
        name = "prompt".into()
    }
    let taken = |name: &str| {
        list.iter()
            .enumerate()
            .any(|(i, t)| Some(i) != at && t.name == name)
    };
    let mut free = name.clone();
    let mut n = 2;
    while taken(&free) {
        let suffix = format!("-{n}");
        free = name
            .chars()
            .take(TEMPLATE_NAME_CHARS - suffix.chars().count())
            .collect();
        free.push_str(&suffix);
        n += 1
    }
    let new = Template { name: free, text };
    match at {
        Some(i) => list[i] = new,
        None => list.push(new),
    }
    s.library.edit = None;
    s.save_settings = true;
    if !s.in_settings {
        s.focus(Focus::Composer)
    }
}

/// Lower case words joined by a dash, so that the name can be typed after a slash.
fn template_name(text: &str) -> String {
    let mut name = String::new();
    for c in text.chars().take(200).flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            name.push(c)
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-')
        }
    }
    if let Some((end, _)) = name.char_indices().nth(TEMPLATE_NAME_CHARS) {
        name.truncate(end)
    }
    name.trim_end_matches('-').into()
}

fn store_instructions(s: &mut State) {
    s.library.due_ns = 0;
    if let Some(text) = s.library.typed.take()
        && text != s.settings.instructions
    {
        s.settings.instructions = text;
        s.save_settings = true;
        s.brief()
    }
}

/// Stores the typed instructions after a pause, and at once when their page is left.
pub fn keep_instructions(s: &mut State, now: u64, closing: bool) {
    if s.library.typed.is_none() {
        return;
    }
    let shown = s.in_settings && s.page.section == Section::Prompts;
    if s.library.due_ns == 0 {
        s.library.due_ns = now.saturating_add(1_000_000_000)
    }
    if closing || !shown || now >= s.library.due_ns {
        store_instructions(s)
    }
}

impl Composer {
    /// Puts a saved prompt in place of the typed name.
    pub(super) fn insert_template(&mut self, text: &str) {
        let caret = text.find(INPUT);
        self.replace(0..self.selection.end, &text.replace(INPUT, ""));
        if let Some(at) = caret {
            self.selection = at..at
        }
        self.dismiss()
    }
}
