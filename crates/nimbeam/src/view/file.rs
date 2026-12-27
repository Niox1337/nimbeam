use super::{
    common::*,
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Key, Place, Rect, Sizing, Ui};

pub const FILE_TAG: u32 = 0x4649_4C45;

/// Opens the file editor popup over the window.
pub fn file_panel(ui: &mut Ui<'_>, s: &mut State, look: &Look) {
    let scrim = ui.overlay(Place::Fill).children(|ui| {
        ui.canvas(Sizing::FILL, Sizing::FILL)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label("Close file")
            .paint(|_| {})
    });
    if scrim.clicked() {
        s.send(Msg::File(FileMsg::Close));
    }
    let (w, h) = ui.window_size();
    let width = (w - 48.).max(200.);
    let height = (h - MENU_TOP - 24. - 2. * MENU_PAD - 38.).max(60.);
    popup(ui, look, 24., MENU_TOP, width, false, |ui| {
        file_bar(ui, s, look);
        if !s.file.message.is_empty() {
            ui.row().w_fill().h(height).center().children(|ui| {
                caption(ui, look, &s.file.message, 13., Face::Regular, SOFT);
            });
            return;
        }
        let now = now_ns();
        let area = ui
            .row()
            .w_fill()
            .h(height)
            .children(|ui| file_body(s, ui, FILE_TAG, now));
        claim(ui, s, &area, Focus::Menu("file"));
        if s.file.page.marked.is_empty() && pressed(ui, s, "file_toolbar") {
            let target = if s.file.other.is_some() {
                "reload"
            } else {
                "editor"
            };
            s.send(Msg::MoveFocus(Focus::Menu(target)));
        }
        let rect = file_rect(area.rect());
        if rect.w > 1.
            && rect.h > 1.
            && !s.file.doc.lines.is_empty()
            && prepare_file(s, rect, ui.font_system(), now)
        {
            ui.request_repaint();
        }
    });
}

fn file_bar(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let f = &s.file;
    ui.row()
        .w_fill()
        .h(38)
        .px(8)
        .gap(6)
        .items_center()
        .children(|ui| {
            if f.doc.dirty() {
                let color = look.color(ACCENT);
                ui.canvas(6., 6.)
                    .pointer_events_none()
                    .aria_label("Unsaved changes")
                    .paint(|p| p.rounded(Rect::new(0., 0., 6., 6.), 3., color));
            } else {
                dot(ui, look, PAPER, 6.);
            }
            ui.column().max_w(170).children(|ui| {
                caption(ui, look, folder_name(&f.path), 13., Face::Medium, INK);
            });
            if f.other.is_some() && (!f.closing || f.resolving) {
                let text = if s.notice.is_empty() {
                    "File changed on disk"
                } else {
                    &s.notice
                };
                caption(ui, look, text, 12., Face::Regular, SOFT).w_fill();
                let r = chip(ui, look, "Reload", |_| {});
                claim(ui, s, &r, Focus::Menu("reload"));
                on(s, r, || Msg::File(FileMsg::Reload));
                let r = chip(ui, look, "Keep mine", |_| {});
                claim(ui, s, &r, Focus::Menu("keep"));
                on(s, r, || Msg::File(FileMsg::Keep));
                if f.closing {
                    let r = chip(ui, look, "Cancel", |_| {});
                    claim(ui, s, &r, Focus::Menu("cancel"));
                    on(s, r, || Msg::File(FileMsg::Cancel));
                }
            } else if f.closing {
                caption(ui, look, "Save changes?", 12., Face::Regular, SOFT).w_fill();
                let r = chip(ui, look, "Save", |_| {});
                on(s, r, || Msg::File(FileMsg::Save));
                let r = chip(ui, look, "Discard", |_| {});
                on(s, r, || Msg::File(FileMsg::Discard));
                let r = chip(ui, look, "Cancel", |_| {});
                claim(ui, s, &r, Focus::Menu("cancel"));
                on(s, r, || Msg::File(FileMsg::Cancel));
            } else if f.search.open {
                ui.row().w_fill().children(|_| {});
                let r = ui
                    .row()
                    .w(170)
                    .h(26)
                    .px(6)
                    .items_center()
                    .rounded(look.radius(6.))
                    .bg(look.color(MIST))
                    .children(|ui| {
                        field(ui, look, "Find in file", &f.search.field, |text| {
                            s.send(Msg::File(FileMsg::Query(text)))
                        })
                    });
                claim(ui, s, &r, Focus::Menu("query"));
                if r.focused() {
                    if ui.take_key(Key::Escape) {
                        s.send(Msg::File(FileMsg::Escape));
                    }
                    for (id, back) in [("field_confirm", false), ("field_previous", true)] {
                        if pressed(ui, s, id) {
                            s.send(Msg::File(FileMsg::Next(back)));
                        }
                    }
                }
                let result = if f.search.count == 0 && !f.search.field.is_empty() {
                    "No match"
                } else {
                    ""
                };
                caption(ui, look, result, 12., Face::Regular, SOFT).w(62);
                let r = icon_button(ui, look, "chevron.up", "Previous match");
                on(s, r, || Msg::File(FileMsg::Next(true)));
                let r = icon_button(ui, look, "chevron.down", "Next match");
                on(s, r, || Msg::File(FileMsg::Next(false)));
                let r = icon_button(ui, look, "xmark", "Close find");
                on(s, r, || Msg::File(FileMsg::Escape));
            } else {
                let parent = std::path::Path::new(&f.path)
                    .parent()
                    .and_then(|p| p.to_str())
                    .unwrap_or("");
                let text = if s.notice.is_empty() {
                    parent
                } else {
                    &s.notice
                };
                caption(ui, look, text, 12., Face::Regular, SOFT).w_fill();
                if f.readonly {
                    caption(
                        ui,
                        look,
                        "Read only · Invalid UTF-8",
                        12.,
                        Face::Regular,
                        SOFT,
                    );
                }
            }
            ui.row().size(28, 26).children(|ui| {
                if !f.doc.sel.empty() && !f.closing {
                    let alpha = arriving(ui);
                    let r = ui.row().opacity(alpha).children(|ui| {
                        icon_button(ui, look, "paperclip", "Add selected lines to prompt")
                    });
                    on(s, r, || Msg::File(FileMsg::Reference));
                }
            });
            if !f.closing {
                let r = icon_button(ui, look, "square.and.arrow.up", "Open in default app");
                on(s, r, || Msg::File(FileMsg::DefaultApp));
            }
            let r = icon_button(ui, look, "arrow.up.right", "Open in editor");
            claim(ui, s, &r, Focus::Menu("editor"));
            on(s, r, || Msg::File(FileMsg::External));
            let r = icon_button(ui, look, "xmark", "Close file");
            on(s, r, || Msg::File(FileMsg::Close));
        });
}
