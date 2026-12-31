use super::{
    common::*,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Key, Rect, Ui};
use nimbeam_locale::{t, tr};

pub const FILE_TAG: u32 = 0x4649_4C45;

/// Opens the file editor popup over the window.
pub fn file_panel(ui: &mut Ui<'_>, s: &mut State, look: &Look) {
    let shown = slide(ui, "file", s.file.open());
    if !s.file.open() {
        if shown > 0. {
            ui.row()
                .absolute()
                .inset(0)
                .bg(veil_color(look))
                .opacity(shown)
                .children(|_| {});
        }
        return;
    }
    if veil(ui, look, t!("Close file")).clicked() {
        s.send(Msg::File(FileMsg::Close));
    }
    let (w, h) = ui.window_size();
    let width = (w - 48.).max(200.);
    let height = (h - MENU_TOP - 24. - 2. * MENU_PAD - 45.).max(60.);
    popup(ui, look, 24., MENU_TOP, width, false, |ui| {
        file_bar(ui, s, look);
        ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
        ui.row().w_fill().h(6).children(|_| {});
        if !s.file.message.is_empty() {
            ui.row().w_fill().h(height).px(24).center().children(|ui| {
                ink(
                    ui,
                    look,
                    tr(&s.file.message),
                    13.,
                    Face::Regular,
                    SOFT,
                    false,
                )
                .w_fill()
                .text_align(cpui::Align::Center);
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
                let color = look.foreground(ACCENT);
                ui.canvas(6., 6.)
                    .pointer_events_none()
                    .aria_label(t!("Unsaved changes"))
                    .paint(|p| p.rounded(Rect::new(0., 0., 6., 6.), 3., color));
            } else {
                dot(ui, look, PAPER, 6.);
            }
            let (_, bar) = ui.row().absolute().inset(0).children_with_response(|_| {});
            let shown = ui.pointer().is_some_and(|(x, y)| bar.rect().contains(x, y));
            let least = if f.search.open || f.other.is_some() {
                132.
            } else {
                208.
            };
            let width = least + ((ui.window_size().0 - 760.) * 0.3).max(0.);
            let title = ui.row().max_w(width).layout_priority(1.).children(|ui| {
                caption(ui, look, folder_name(&f.path), 13., Face::Semibold, INK)
                    .aria_role(cpui::accesskit::Role::Heading)
                    .response()
            });
            hint_label(ui, look, &title, &f.path, "");
            if f.other.is_some() && (!f.closing || f.resolving) {
                let text = if s.notice.is_empty() {
                    t!("File changed on disk")
                } else {
                    &s.notice
                };
                symbol(ui, look, "exclamationmark.circle.fill", 14., WAIT);
                let warning = caption(ui, look, text, 13., Face::Medium, INK)
                    .w_fill()
                    .response();
                hint_label(ui, look, &warning, text, "");
                let r = chip(ui, look, t!("Reload"), |_| {});
                claim(ui, s, &r, Focus::Menu("reload"));
                on(s, r, || Msg::File(FileMsg::Reload));
                let r = chip(ui, look, t!("Keep mine"), |_| {});
                claim(ui, s, &r, Focus::Menu("keep"));
                on(s, r, || Msg::File(FileMsg::Keep));
                if f.closing {
                    let r = chip(ui, look, t!("Cancel"), |_| {});
                    claim(ui, s, &r, Focus::Menu("cancel"));
                    on(s, r, || Msg::File(FileMsg::Cancel));
                }
            } else if f.closing {
                caption(ui, look, t!("Save changes?"), 13., Face::Medium, INK).w_fill();
                let r = main_button(ui, look, t!("Save"), INK);
                on(s, r, || Msg::File(FileMsg::Save));
                let r = chip(ui, look, t!("Discard"), |_| {});
                on_single(s, r, || Msg::File(FileMsg::Discard));
                let r = chip(ui, look, t!("Cancel"), |_| {});
                claim(ui, s, &r, Focus::Menu("cancel"));
                on(s, r, || Msg::File(FileMsg::Cancel));
            } else if f.search.open {
                ui.row().w_fill().children(|_| {});
                if f.search.count == 0 && !f.search.field.is_empty() {
                    caption(ui, look, t!("No match"), 12., Face::Regular, SOFT);
                }
                let r = ui
                    .row()
                    .w(170)
                    .h(26)
                    .px(6)
                    .items_center()
                    .rounded(look.radius(6.))
                    .bg(look.color(MIST))
                    .focus_within(|st| st.ring(1, look.color(ACCENT)))
                    .children(|ui| {
                        field(ui, look, t!("Find in file"), &f.search.field, |text| {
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
                let r = icon_button(ui, look, "chevron.up", t!("Previous match"));
                on(s, r, || Msg::File(FileMsg::Next(true)));
                let r = icon_button(ui, look, "chevron.down", t!("Next match"));
                on(s, r, || Msg::File(FileMsg::Next(false)));
                let r = icon_button(ui, look, "xmark", t!("Close find"));
                on(s, r, || Msg::File(FileMsg::Escape));
            } else {
                let path = nimbeam_core::shown_folder(&f.path);
                let parent = std::path::Path::new(path.as_ref())
                    .parent()
                    .and_then(|p| p.to_str())
                    .unwrap_or("");
                let text = if s.notice.is_empty() {
                    parent
                } else {
                    &s.notice
                };
                caption(ui, look, text, 13., Face::Regular, SOFT);
                ui.row().size(32, 34).children(|ui| {
                    if corner(ui, look, shown, &[("doc.on.doc", t!("Copy path"))]).is_some() {
                        ui.copy_text(&f.path);
                    }
                });
                ui.row().w_fill().children(|_| {});
                if f.readonly {
                    caption(
                        ui,
                        look,
                        t!("Read only · Invalid UTF-8"),
                        12.,
                        Face::Regular,
                        SOFT,
                    )
                    .layout_priority(1.);
                }
            }
            if !f.closing && !f.doc.sel.empty() {
                ui.row().size(28, 26).children(|ui| {
                    let alpha = arriving(ui);
                    let r = ui.row().opacity(alpha).children(|ui| {
                        icon_button(ui, look, "paperclip", t!("Add selected lines to prompt"))
                    });
                    on(s, r, || Msg::File(FileMsg::Reference));
                });
            }
            if !f.closing {
                if !f.search.open && f.message.is_empty() && f.other.is_none() && !f.readonly {
                    ui.row().size(32, 34).children(|ui| {
                        if corner(ui, look, shown, &[("doc.on.doc", t!("Copy file contents"))])
                            .is_some()
                        {
                            ui.copy_text(f.doc.text());
                        }
                    });
                }
                let r = icon_button(ui, look, "square.and.arrow.up", t!("Open in default app"));
                on(s, r, || Msg::File(FileMsg::DefaultApp));
            }
            let r = icon_button(ui, look, "arrow.up.right", t!("Open in editor"));
            claim(ui, s, &r, Focus::Menu("editor"));
            on(s, r, || Msg::File(FileMsg::External));
            let r = icon_button(ui, look, "xmark", t!("Close file"));
            on(s, r, || Msg::File(FileMsg::Close));
        });
}
