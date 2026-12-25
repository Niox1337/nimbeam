use super::{
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Rect, Ui};
use nimbeam_core::Slash;

/// Files or commands that match the word before the caret. The prompt keeps the focus.
pub fn mention_menu(ui: &mut Ui<'_>, s: &State, look: &Look, card: Rect) {
    let m = &s.composer.mentions;
    let slash = !m.commands.is_empty();
    let count = m.count();
    let first = m.selected / 5 * 5;
    let width = if slash { 440. } else { 360. };
    let (_, area) = popup(ui, look, card.x, card.y - 6., width, true, |ui| {
        if count == 0 {
            let text = if m.folder.is_empty() {
                "Finding files…"
            } else {
                "No matching files"
            };
            menu_row(ui, look, false).children(|ui| menu_text(ui, look, text, SOFT, Face::Regular))
        }
        for at in first..count.min(first + 5) {
            let chosen = at == m.selected;
            let r = ui.key(at, |ui| {
                menu_row(ui, look, chosen).children(|ui| match m.commands.get(at) {
                    Some(item) => command_row(ui, look, item, chosen),
                    None => {
                        let path = &m.files[m.matches[at]];
                        menu_mark(ui, look, "doc", SOFT);
                        menu_text(ui, look, path, INK, Face::Regular);
                        action(ui, path, chosen, MENU_H)
                    }
                })
            });
            on(s, r, || Msg::Compose(Writing::Mention(at)))
        }
    });
    if ui.input().pressed
        && let Some((x, y)) = ui.pointer()
        && !area.rect().contains(x, y)
        && !card.contains(x, y)
    {
        s.send(Msg::Dismiss)
    }
}
fn command_row(ui: &mut Ui<'_>, look: &Look, item: &Slash, chosen: bool) -> cpui::Response {
    let name = format!("/{}", item.name);
    let line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (hint, about) = (line(&item.hint), line(&item.description));
    ui.row()
        .max_w(200)
        .children(|ui| caption(ui, look, &name, 13., Face::Medium, INK).response());
    if !hint.is_empty() {
        ui.row()
            .max_w(128)
            .children(|ui| caption(ui, look, &hint, 12., Face::Regular, SOFT).response());
    }
    caption(ui, look, &about, 12., Face::Regular, SOFT).w_fill();
    action(ui, &format!("{name} {hint} {about}"), chosen, MENU_H)
}
