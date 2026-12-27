use crate::*;
use cpui::Mods;

pub enum EditorMsg {
    Type(String, u64),
    InsertLine,
    Mark(String, usize, u64),
    Focus(bool),
    Edit(EditKey),
    Vertical(bool, Mods),
    Down(f32, f32, u32, bool),
    Drag(f32, f32),
    Release,
    Scroll(f32),
}
pub fn update_editor(s: &mut State, action: EditorMsg) {
    if matches!(action, EditorMsg::InsertLine) {
        s.composer.insert("\n");
        s.match_commands()
    }
}
