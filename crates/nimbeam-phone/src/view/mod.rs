mod blocks;
mod card;
mod changes;
mod list;
mod pair;
mod parts;
mod projects;
mod sheets;
mod task;
mod thread;

use crate::app::{Ask, Remote};
use cpui::{Motion, Ui};
use parts::*;
pub use parts::{Look, theme};

pub fn show(ui: &mut Ui<'_>, app: &mut Remote) -> Option<Ask> {
    app.look.follow(ui);
    let pairing = app.adding || app.offer.is_some() || app.pairing() || !app.paired();
    let thread = app.session.thread();
    let new = app.session.new;
    let page = ui.animate_with("page", f32::from(thread.is_some()), Motion::new(MOTION));
    let task = ui.animate_with("new", f32::from(new), Motion::new(MOTION));
    let x = if thread.is_some() {
        (1. - page) * ui.window_size().0
    } else {
        0.
    };
    let y = if new {
        (1. - task) * app.look.height
    } else {
        0.
    };
    let width = (WIDTH + EDGE * 2.).min(ui.available_width());
    let ask = ui
        .column()
        .w(width)
        .self_center()
        .h_fill()
        .translate(x, y)
        .children(|ui| {
            ui.key((pairing, new, thread), |ui| {
                if pairing {
                    pair::page(ui, app)
                } else if new {
                    task::page(ui, app)
                } else if thread.is_some() {
                    thread::page(ui, app)
                } else {
                    list::page(ui, app)
                }
            })
        });
    sheets::show(ui, app).or(ask)
}
