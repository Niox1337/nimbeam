use super::super::{
    settings_sections::heading,
    theme::{Face, caption, ink},
    widgets::*,
};
use crate::*;
use cpui::{Key, Ui};
use nimbeam_core::Template;
use nimbeam_locale::t;

/// Draws the general instructions and the saved prompts.
pub fn prompt_rows(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let text = s.library.typed.as_ref();
    let text = text.unwrap_or(&s.settings.instructions);
    ui.column().w_fill().px(8).pt(8).gap(6).children(|ui| {
        heading(ui, look, t!("Instructions for all agents"));
        let (label, hint) = (
            t!("Instructions for all agents"),
            t!("What every agent should know"),
        );
        let r = named_box(ui, look, label, hint, text, 4, |text| {
            s.send(Msg::Library(LibraryMsg::Instructions(text)))
        });
        if r.lost_focus() {
            s.send(Msg::Library(LibraryMsg::Store))
        }
        let note = t!("Projects can add their own.");
        caption(ui, look, note, 12., Face::Regular, SOFT).w_fill();
    });
    menu_rule(ui, look);
    ui.column().w_fill().px(8).pt(6).pb(4).children(|ui| {
        heading(ui, look, t!("Saved prompts"));
    });
    for (i, t) in s.settings.templates.iter().enumerate() {
        ui.key(("template", i), |ui| template_row(ui, s, look, t));
    }
    let r = add_item(ui, look, t!("New prompt"));
    on(s, r, || Msg::Library(LibraryMsg::Add(String::new())))
}

fn template_row(ui: &mut Ui<'_>, s: &State, look: &Look, t: &Template) {
    ui.row().w_fill().items_center().gap(4).children(|ui| {
        let r = menu_row(ui, look, false).children(|ui| {
            menu_mark(ui, look, "bookmark", SOFT);
            ui.row()
                .w(144)
                .children(|ui| caption(ui, look, &t.name, 13., Face::Regular, INK).response());
            let text: Vec<_> = t.text.split_whitespace().take(30).collect();
            caption(ui, look, &text.join(" "), 12., Face::Regular, SOFT).w_fill();
            action(ui, &t!("Edit {name}", name = t.name), false, MENU_H)
        });
        on(s, r, || Msg::Library(LibraryMsg::Edit(t.name.clone())));
        let r = icon_button(ui, look, "trash", &t!("Remove {name}", name = t.name));
        on(s, r, || Msg::Library(LibraryMsg::Remove(t.name.clone())))
    });
}

/// Draws the popup with the name and the text of one saved prompt.
pub fn template_popup(ui: &mut Ui<'_>, s: &State, look: &Look, edit: &TemplateEdit) {
    let (w, h) = ui.window_size();
    let width = 460f32.min(w - 24.);
    if ui.take_key(Key::Escape) || outside_dialog(ui, look) && !edit.changed {
        s.send(Msg::Dismiss)
    }
    let title = if edit.old.is_empty() {
        t!("New prompt")
    } else {
        t!("Edit prompt")
    };
    popup(ui, look, (w - width) / 2., h / 5., width, false, |ui| {
        ui.column().w_fill().p(12).gap(10).children(|ui| {
            caption(ui, look, title, 14., Face::Semibold, INK)
                .aria_role(cpui::accesskit::Role::Heading);
            let r = framed_box(
                ui,
                look,
                (t!("Name"), t!("Name (optional)")),
                &edit.name,
                1,
                Some(TEMPLATE_NAME_CHARS),
                |name| s.send(Msg::Library(LibraryMsg::Name(name))),
            );
            claim(ui, s, &r, Focus::Menu("template_name"));
            if r.submitted() {
                s.send(Msg::Library(LibraryMsg::Save))
            }
            let r = text_box(ui, look, t!("Text"), &edit.text, 6, |text| {
                s.send(Msg::Library(LibraryMsg::Text(text)))
            });
            claim(ui, s, &r, Focus::Menu("template_text"));
            let note = t!("Type / and the name to use it. The caret goes to {input}.");
            let (note, tone) = match edit.problem() {
                "" => (note, SOFT),
                problem => (problem, FAULT),
            };
            ink(ui, look, note, 12., Face::Regular, tone, false).w_fill();
            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                let r = chip(ui, look, t!("Cancel"), |_| {});
                on(s, r, || Msg::Dismiss);
                let r = main_button(ui, look, t!("Save"), INK);
                on(s, r, || Msg::Library(LibraryMsg::Save))
            });
        });
    });
}
