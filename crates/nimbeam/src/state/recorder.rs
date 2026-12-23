use crate::*;
use nimbeam_core::Chord;
#[derive(Default)]
pub struct Recorder {
    pub at: usize,
    pub adding: bool,
    pub error: bool,
    pub keys: Vec<Chord>,
    pub conflict: String,
}
pub enum BindingEdit {
    Filter(String),
    Record(usize, bool),
    Capture(Option<Chord>),
    Remove(usize),
    Restore(usize),
    Replace,
}
pub fn edit_binding(s: &mut State, edit: BindingEdit) {
    if !s.in_settings || s.page.section != Section::Shortcuts {
        return;
    }
    let bindings = s.settings.bindings();
    let rows = &bindings.rows;
    let mut r = s.page.recorder.take().unwrap_or(Recorder {
        at: rows.len(),
        ..Recorder::default()
    });
    let mut replace = false;
    match edit {
        BindingEdit::Filter(change) => {
            s.page.filter = change;
            return;
        }
        BindingEdit::Record(at, adding) => {
            if at >= rows.len() {
                return;
            }
            s.page.recorder = Some(Recorder {
                at,
                adding,
                ..Recorder::default()
            });
            s.focus = Some(Focus::Menu("capture"));
            return;
        }
        BindingEdit::Capture(chord) => {
            let Some(row) = rows.get(r.at) else { return };
            let Some(c) = chord else {
                r.error = true;
                s.page.recorder = Some(r);
                return;
            };
            if r.adding {
                r.keys.clone_from(&row.keys)
            }
            if !r.keys.contains(&c) {
                r.keys.push(c)
            }
        }
        BindingEdit::Remove(at) => {
            r = Recorder {
                at,
                ..Recorder::default()
            }
        }
        BindingEdit::Restore(at) => {
            let Some(row) = rows.get(at) else { return };
            r = Recorder {
                at,
                keys: row.defaults.clone(),
                ..Recorder::default()
            }
        }
        BindingEdit::Replace => {
            if r.conflict.is_empty() {
                return;
            }
            replace = true
        }
    }
    if r.at >= rows.len() {
        return;
    }
    let conflict = bindings
        .conflicts(r.at, &r.keys)
        .into_iter()
        .map(|i| rows[i].label.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if !conflict.is_empty() && (!replace || r.conflict != conflict) {
        r.conflict = conflict;
        s.page.recorder = Some(r);
        s.focus = Some(Focus::Menu("replace"));
        return;
    }
    s.settings.rebind(r.at, &r.keys);
    s.save_settings = true
}
pub fn send_custom(s: &State) -> bool {
    s.settings
        .bindings()
        .rows
        .iter()
        .any(|r| matches!(r.id.as_str(), "send" | "new_line") && r.keys != r.defaults)
}
