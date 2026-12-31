use super::{
    feed::working,
    markdown::{Reply, markdown},
    reply::render_row,
    theme::{Face, ink},
    widgets::*,
};
use crate::*;
use cpui::Ui;
use nimbeam_core::SideState;
use nimbeam_locale::t;

/// The answers as they were last read, with their texts.
type Read = Vec<(String, Reply)>;
pub(super) const SIDE_BUTTONS: f32 = 52.;

/// Draws the questions beside the open thread and their answers.
pub fn side_notes(ui: &mut Ui<'_>, s: &State, look: &Look, available: f32) -> f32 {
    let Some(notes) = s.current.and_then(|id| s.sides.get(&id)) else {
        return 0.;
    };
    let room = (ui.window_size().1 * 0.4)
        .max(96.)
        .min(available.max(SIDE_BUTTONS));
    let mut read = ui.local_mut("side_read", Read::new, std::mem::take);
    read.resize_with(notes.len(), Default::default);
    let mut opened = None;
    let row = ui.row().w_fill().gap(4).items_start();
    let (_, row) = row.children_with_response(|ui| {
        let list = ui.scroll().w_fill().max_h(room).stick_to_end();
        list.children(|ui| {
            for (k, (note, (text, reply))) in notes.iter().zip(&mut read).enumerate() {
                if *text != note.answer {
                    text.clone_from(&note.answer);
                    *reply = markdown(k as u64, text, &s.reading.files)
                }
                ui.key(k, |ui| {
                    ui.row().w_fill().gap(5).px(7).py(6).children(|ui| {
                        lead_mark(ui, |ui| symbol(ui, look, "text.bubble", 12., ACCENT));
                        ink(ui, look, &note.question, 13., Face::Medium, SOFT, false).w_fill();
                    });
                    ui.column().w_fill().px(7).pb(8).children(|ui| {
                        if note.state == SideState::Failed {
                            ink(ui, look, &note.answer, 13., Face::Regular, FAULT, false).w_fill();
                            return;
                        }
                        for row in 0..reply.blocks.len() {
                            let pick = &mut crate::select::Pick::default();
                            let link =
                                ui.key(row, |ui| render_row(ui, look, pick, k, reply, row, None));
                            opened = link.map(String::from).or(opened.take())
                        }
                        if matches!(note.state, SideState::Waiting | SideState::Running) {
                            working(ui, look, t!("Answering"))
                        }
                    })
                })
            }
        });
        ui.column().children(|ui| {
            let r = icon_button(ui, look, "xmark", t!("Close side questions"));
            on(s, r, || Msg::Side(SideMsg::Close));
            let last = notes.last().filter(|n| n.state == SideState::Done);
            if let Some(note) = last
                && icon_button(ui, look, "doc.on.doc", t!("Copy answer")).clicked()
            {
                ui.copy_text(note.answer.clone())
            }
        })
    });
    ui.local_mut("side_read", Read::new, |kept| *kept = read);
    ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
    if let Some(link) = opened {
        s.send(Msg::Read(crate::Read::Open(Destination::Link(link))))
    }
    row.rect().h
}
