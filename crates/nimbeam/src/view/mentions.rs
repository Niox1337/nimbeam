use super::{
    menus::{DETAIL_W, WIDE_W},
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Rect, Ui};
use nimbeam_core::Slash;
use nimbeam_locale::t;

/// Files or commands that match the word before the caret. The prompt keeps the focus.
pub fn mention_menu(ui: &mut Ui<'_>, s: &State, look: &Look, card: Rect) {
    let m = &s.composer.mentions;
    let slash = m.slash();
    let count = m.count();
    let first = m.selected / 5 * 5;
    let width = if slash { WIDE_W } else { DETAIL_W };
    let (_, area) = popup(ui, look, card.x, card.y - 6., width, true, |ui| {
        if count == 0 {
            let text = if m.folder.is_empty() {
                t!("Finding files…")
            } else {
                t!("No matching files")
            };
            menu_row(ui, look, false).children(|ui| menu_text(ui, look, text, SOFT, Face::Regular))
        }
        for at in first..count.min(first + 5) {
            let chosen = at == m.selected;
            let r = ui.key(at, |ui| {
                menu_row(ui, look, chosen).children(|ui| match m.commands.get(at) {
                    Some(item) => {
                        menu_mark(ui, look, "terminal", SOFT);
                        command_row(ui, look, item, chosen)
                    }
                    None if slash => {
                        let t = &m.templates[at - m.commands.len()];
                        let text = t.text.split_whitespace().take(20).collect::<Vec<_>>();
                        let item = Slash {
                            name: t.name.clone(),
                            description: text.join(" "),
                            ..Default::default()
                        };
                        menu_mark(ui, look, "bookmark", SOFT);
                        command_row(ui, look, &item, chosen)
                    }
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
    ui.row().w(180).items_center().gap(6).children(|ui| {
        caption(ui, look, &name, 13., Face::Medium, INK);
        if !hint.is_empty() {
            caption(ui, look, &hint, 12., Face::Regular, SOFT).w_fill();
        }
    });
    caption(ui, look, &about, 12., Face::Regular, SOFT).w_fill();
    action(ui, &format!("{name} {hint} {about}"), chosen, MENU_H)
}
