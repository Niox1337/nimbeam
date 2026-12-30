use super::parts::*;
use crate::app::{Ask, Remote};
use cpui::{Align, Key, Ui, accesskit::Role};
use nimbeam_locale::t;
use nimbeam_style::palettes::*;

/// Shown until the phone has a computer.
pub fn page(ui: &mut Ui<'_>, app: &mut Remote) -> Option<Ask> {
    let mut ask = None;
    let paper = app.look.color(PAPER);
    ui.scroll().w_fill().h_fill().bg(paper).children(|ui| {
        let column = ui.column().w_fill().self_center();
        column
            .px(EDGE)
            .min_h(app.look.height)
            .justify_center()
            .pt(GROUP)
            .pb(GROUP)
            .gap(PAD)
            .items_center()
            .children(|ui| {
                icon(ui, &app.look);
                let look = &app.look;
                let title = words(ui, look, "Nimbeam", NAME, INK).font_semibold();
                title.aria_role(Role::Heading);
                if let Some(offer) = &app.offer {
                    let first = &offer.addresses[0];
                    let host = match first.split_once("://") {
                        Some((_, relay)) => relay,
                        None => first.rsplit_once(':').map_or("", |a| a.0),
                    };
                    let text = t!("Connect this phone to the computer at {host}?", host);
                    instruction(ui, look, &text);
                    if button(ui, t!("Connect"), true, true).clicked() {
                        ask = Some(Ask::Accept)
                    }
                    if button(ui, t!("Cancel"), false, true).clicked() {
                        ask = Some(Ask::Cancel)
                    }
                } else if app.pairing() {
                    ui.row().gap(GAP).items_center().children(|ui| {
                        ring(ui, look, None);
                        words(ui, look, t!("Connecting…"), TEXT, SOFT);
                    });

                    if button(ui, t!("Cancel"), false, true).clicked() {
                        ask = Some(Ask::Cancel)
                    }
                } else {
                    let text = t!("Scan the code in Settings → Devices on your computer.");
                    instruction(ui, look, text);
                    let field = ui
                        .text_input(&mut app.link)
                        .placeholder(t!("Or paste the link"));
                    let field = field.w_fill().large().aria_label(t!("Link")).response();
                    if look.shorter && field.focused() {
                        ui.scroll_into_view(&field)
                    }
                    let ready = !app.link.trim().is_empty();
                    let go = button(ui, t!("Connect"), true, ready).clicked();
                    if go || ready && ui.key_pressed_on(&field, Key::Enter) {
                        ask = Some(Ask::Pair(app.link.clone()))
                    }
                    if app.adding && button(ui, t!("Cancel"), false, true).clicked() {
                        ask = Some(Ask::Cancel)
                    }
                }
                if !app.problem.is_empty() && !app.pairing() {
                    let text = words(ui, look, &app.problem, CODE, FAULT);
                    text.w_fill()
                        .text_align(Align::Center)
                        .aria_role(Role::Alert);
                }
            });
    });
    ask
}

fn instruction(ui: &mut Ui<'_>, look: &Look, text: &str) {
    let width = ui.available_width();
    let font = cpui::Font::ui(ui.theme().font_size);
    let length = ui.font_system().measure(font, text);
    let measure = if length > width {
        (length / 2. + GROUP).min(width)
    } else {
        width
    };
    words(ui, look, text, TEXT, SOFT)
        .line_height(READING)
        .w(measure)
        .text_align(Align::Center);
}

/// The mark of the app.
fn icon(ui: &mut Ui<'_>, look: &Look) {
    if let Some(icon) = &look.icon {
        ui.image(icon).size(72, 72).alt("");
    }
}
