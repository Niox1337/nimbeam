use super::servers::entry;
use crate::view::{
    logos::agent_mark,
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Ui, accesskit::Role};
use nimbeam_core::CustomAgent;

/// An agent the user has added, with its command line.
pub(super) fn custom_row(ui: &mut Ui<'_>, s: &State, look: &Look, custom: &CustomAgent) {
    let agent = custom.agent();
    let here = s.usable(agent);
    ui.key(custom.id, |ui| {
        let height = look.spacing(52.).max(46.);
        let row = menu_item(ui, look, false, 8.).w_fill().h(height).gap(10);
        row.children(|ui| {
            ui.row()
                .w(LOGO)
                .opacity(if here { 1. } else { 0.5 })
                .children(|ui| {
                    face(ui, s, look, agent, LOGO);
                });
            let r = action(ui, &format!("Edit {}", custom.name), false, height);
            on(s, r, || Msg::Custom(CustomMsg::Edit(custom.id)));
            let tone = if here { INK } else { SOFT };
            hint_label(ui, look, &r, &custom.name, "");
            ui.column().w_fill().min_w(0).gap(2).children(|ui| {
                caption(ui, look, &custom.name, 13., Face::Regular, tone).w_fill();
                caption(ui, look, &custom.command, 12., Face::Regular, FAINT).w_fill();
            });
            if !here {
                caption(ui, look, "Not found", 12., Face::Regular, WAIT);
            }
            let r = icon_button(ui, look, "trash", &format!("Remove {}", custom.name));
            on(s, r, || Msg::Custom(CustomMsg::Remove(custom.id)));
            let used = s.settings.uses(agent);
            let r = on_off(ui, look, &format!("Use {}", custom.name), used);
            if r.changed() {
                s.send(Msg::Use(agent, !used))
            }
        });
    });
}

pub(super) fn custom_popup(ui: &mut Ui<'_>, s: &State, look: &Look, edit: &CustomAgent) {
    let (w, h) = ui.window_size();
    let width = 420.;
    behind(ui, s, look);
    popup(ui, look, (w - width) / 2., h / 4., width, false, |ui| {
        ui.column().w_fill().p(12).gap(10).children(|ui| {
            let title = if edit.id == 0 {
                "Add agent"
            } else {
                "Edit agent"
            };
            caption(ui, look, title, 14., Face::Semibold, INK).aria_role(Role::Heading);
            let problem = if edit.name.is_empty() {
                ""
            } else {
                edit.name_problem(&s.settings.custom_agents)
            };
            let name = |text| Msg::Custom(CustomMsg::Name(text));
            let label = ("agent name", "Name");
            let line = ui.row().w_fill().items_start().gap(6);
            let mut save = line.children(|ui| {
                ui.row().pt(20).h(50).items_center().children(|ui| {
                    let r = square(ui, look, "Choose icon", false, |ui| {
                        let own = s.pictures.image(PictureUse::Icon);
                        let image = look.logos.logo(usize::MAX, own);
                        agent_mark(ui, image, "Icon", LOGO);
                    });
                    on(s, r, || Msg::Custom(CustomMsg::ChooseIcon));
                    if !edit.icon.is_empty() {
                        let r = icon_button(ui, look, "xmark", "Remove icon");
                        on(s, r, || Msg::Custom(CustomMsg::RemoveIcon));
                    }
                });
                entry(ui, s, look, label, &edit.name, problem, name)
            });
            let problem = if edit.command.is_empty() {
                ""
            } else {
                CustomState::command_problem(edit)
            };
            let command = |text| Msg::Custom(CustomMsg::Command(text));
            let label = ("agent command", "Command that starts ACP");
            save |= entry(ui, s, look, label, &edit.command, problem, command);
            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                on(s, chip(ui, look, "Cancel", |_| {}), || Msg::Dismiss);
                if main_button(ui, look, "Save", INK).clicked() || save {
                    s.send(Msg::Custom(CustomMsg::Save))
                }
            });
        });
    });
}
