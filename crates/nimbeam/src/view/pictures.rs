use super::{
    settings_sections::{setting_row, step_button, value_row},
    theme::{Face, caption},
    widgets::*,
};
use crate::*;
use cpui::{Sizing, Ui};
use nimbeam_locale::t;

/// Opens the background picture dialog from the appearance section.
pub fn background_row(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let path = s.settings.pictures.backdrop(s.is_dark());
    let label = if path.is_empty() {
        t!("None")
    } else {
        folder_name(path)
    };
    let r = value_row(ui, look, t!("Background"), label, s.pictures.edit.is_some());
    on(s, r, || Msg::Picture(PictureAction::Open));
}

fn picture_choice(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    label: &str,
    chosen: bool,
    msg: impl FnOnce() -> PictureAction,
) {
    let r = menu_item(ui, look, chosen, 8.)
        .w(Sizing::Fit)
        .h(26)
        .children(|ui| {
            caption(
                ui,
                look,
                label,
                12.,
                Face::Medium,
                if chosen { INK } else { SOFT },
            );
            action(ui, label, chosen, 26.)
        });
    on(s, r, || Msg::Picture(msg()));
}

/// Dialog for configuring default and dark window background pictures.
pub fn picture_popup(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let Some(dark) = s.pictures.edit else {
        return;
    };
    let p = &s.settings.pictures;
    let image = s.background(dark);
    let empty = if dark {
        p.background_dark.is_empty()
    } else {
        p.background.is_empty()
    };
    behind(ui, s, look);
    let (w, h) = ui.window_size();
    let width = super::menus::WIDE_W;
    popup(
        ui,
        look,
        (w - width) / 2.,
        (h - 180. - 4. * look.spacing(40.)) / 2.,
        width,
        false,
        |ui| {
            ui.row()
                .w_fill()
                .h(40)
                .gap(4)
                .items_center()
                .px(8)
                .children(|ui| {
                    picture_choice(ui, s, look, t!("Default"), !dark, || {
                        PictureAction::Edit(false)
                    });
                    picture_choice(ui, s, look, t!("Dark"), dark, || PictureAction::Edit(true));
                    ui.row().w_fill().h(1).children(|_| {});
                    let choose = chip(ui, look, t!("Choose…"), |_| {});
                    on(s, choose, || Msg::Picture(PictureAction::Choose));
                    if !empty {
                        let remove = icon_button(ui, look, "trash", t!("Remove background"));
                        on(s, remove, || Msg::Picture(PictureAction::Remove));
                    }
                });
            ui.row()
                .w_fill()
                .h(132)
                .rounded(look.radius(7.))
                .bg(look.color(MIST))
                .center()
                .overflow_hidden()
                .children(|ui| {
                    if let Some(bitmap) = image {
                        let (sw, sh) = if s.pictures.size.0 > 0. && s.pictures.size.1 > 0. {
                            s.pictures.size
                        } else {
                            let (bw, bh) = bitmap.size();
                            (bw as f32, bh as f32)
                        };
                        let scale = ((width - 2. * MENU_PAD) / sw.max(1.)).min(132. / sh.max(1.));
                        ui.row().opacity(p.opacity() as f32).children(|ui| {
                            ui.image(bitmap)
                                .size((sw * scale).max(1.), (sh * scale).max(1.))
                                .alt(t!("Background preview"));
                        });
                    } else {
                        let text = if empty {
                            t!("No picture")
                        } else {
                            folder_name(p.backdrop(dark))
                        };
                        caption(ui, look, text, 12., Face::Regular, FAINT);
                    }
                });
            setting_row(ui, look, t!("Fit"), |ui| {
                for (kind, name) in [
                    ("cover", t!("Cover")),
                    ("contain", t!("Contain")),
                    ("tile", t!("Tile")),
                    ("center", t!("Center")),
                ] {
                    picture_choice(ui, s, look, name, kind == p.fit(), || {
                        PictureAction::Fit(kind.into())
                    });
                }
            });
            setting_row(ui, look, t!("Opacity"), |ui| {
                let percent = (p.opacity() * 100.).round();
                let less = step_button(ui, look, "minus", t!("Decrease opacity"), percent > 0.);
                on(s, less, || {
                    Msg::Picture(PictureAction::Opacity((percent - 5.) / 100.))
                });
                caption(
                    ui,
                    look,
                    &format!("{}%", percent as u64),
                    13.,
                    Face::Medium,
                    SOFT,
                )
                .w(48)
                .tabular_nums(true)
                .text_align(cpui::Align::Center)
                .line_height(18);
                let more = step_button(ui, look, "plus", t!("Increase opacity"), percent < 100.);
                on(s, more, || {
                    Msg::Picture(PictureAction::Opacity((percent + 5.) / 100.))
                });
            });
            setting_row(ui, look, t!("Blur"), |ui| {
                let blur = p.blur().round();
                let less = step_button(ui, look, "minus", t!("Decrease blur"), blur > 0.);
                on(s, less, || Msg::Picture(PictureAction::Blur(blur - 4.)));
                caption(
                    ui,
                    look,
                    &format!("{} pt", blur as u64),
                    13.,
                    Face::Medium,
                    SOFT,
                )
                .w(48)
                .tabular_nums(true)
                .text_align(cpui::Align::Center)
                .line_height(18);
                let more = step_button(ui, look, "plus", t!("Increase blur"), blur < 100.);
                on(s, more, || Msg::Picture(PictureAction::Blur(blur + 4.)));
            });
            setting_row(ui, look, t!("Area"), |ui| {
                picture_choice(
                    ui,
                    s,
                    look,
                    t!("Conversation"),
                    p.background_area != "window",
                    || PictureAction::Area("conversation".into()),
                );
                picture_choice(
                    ui,
                    s,
                    look,
                    t!("Window"),
                    p.background_area == "window",
                    || PictureAction::Area("window".into()),
                );
            });
        },
    );
}
