use super::{palettes::*, theme::*, widgets::*};
use crate::{Shelf, Sight};
use cpui::Ui;
use nimbeam_core::Media;

/// Draws a picture or a frame of a video, or a card with the name of any other file.
/// Tells whether it was clicked.
pub fn draw_media(
    ui: &mut Ui<'_>,
    look: &Look,
    shelf: &mut Shelf,
    (id, row): (u64, usize),
    kind: Media,
    (link, name): (&str, &str),
    width: f32,
) -> bool {
    let sight = if kind == Media::Audio {
        Sight::Missing
    } else {
        shelf.look(id, row, link, width, ui.scale_factor())
    };
    let icon = match kind {
        Media::Picture => "photo",
        Media::Video => "video",
        Media::Audio => "music",
    };
    let height = match sight {
        Sight::Picture(_, (_, h)) | Sight::Loading((_, h)) => h,
        Sight::Missing => 34.,
    };
    let label = format!("Open {name}");
    let line = look.color(LINE);
    // The frame lies on a row of the full width, so that it never widens the conversation.
    let row = ui.row().w_fill().h(height);
    row.children(|ui| {
        let inner = ui.row().absolute().inset(0).items_start();
        inner.children(|ui| {
            let frame = ui.row().rounded(look.radius(8.)).border(1, line);
            match sight {
                Sight::Picture(bitmap, (w, h)) => {
                    let frame = frame.overflow_hidden().w(w).h(h);
                    let r = frame.children(|ui| {
                        ui.image(&bitmap).w(w).h(h).alt(name);
                        if kind == Media::Video {
                            ui.row().absolute().inset(0).center().children(|ui| {
                                let disc = ui.row().size(44, 44).rounded(look.radius(22.)).center();
                                disc.bg(look.color(INK).alpha(0.90)).children(|ui| {
                                    symbol_in(ui, look, "play.fill", 18., look.color(PAPER))
                                });
                            });
                        }
                        action(ui, &label, false, h)
                    });
                    hint_label(ui, look, &r, &label, "");
                    r.clicked()
                }
                Sight::Loading((w, h)) => {
                    let frame = frame.w(w).h(h).center().bg(look.color(MIST));
                    frame.children(|ui| symbol(ui, look, icon, 18., FAINT));
                    false
                }
                Sight::Missing => {
                    let frame = frame.h(34).max_w(width).px(10).gap(8).items_center();
                    let hover = look.color(HOVER);
                    let r = frame.hover(|s| s.bg(hover)).children(|ui| {
                        symbol(ui, look, icon, 15., SOFT);
                        caption(ui, look, name, 13., Face::Regular, INK).w_fill();
                        action(ui, &label, false, 34.)
                    });
                    hint_label(ui, look, &r, &label, "");
                    r.clicked()
                }
            }
        })
    })
}

impl<'a> super::feed::Sheet<'a, '_> {
    pub fn media(
        &self,
        ui: &mut Ui<'_>,
        pick: &mut crate::select::Pick,
        at: usize,
        row: usize,
    ) -> Option<&'a str> {
        use super::{markdown::Kind, reply::render_row};
        use crate::{ActivityMsg, Export, Msg};
        let reply = self.texts[at].reply();
        let Kind::Media(kind, link) = &reply.blocks[row].kind else {
            return None;
        };
        let spot = (reply.id, row);
        let look = self.look;
        let width = ui.available_width();
        let (opened, area) = ui.column().w_fill().min_h(34).children_with_response(|ui| {
            let opened = render_row(ui, look, pick, at, reply, row, None);
            let sight = if *kind == Media::Audio {
                Sight::Missing
            } else {
                pick.media
                    .look(reply.id, row, link, width, ui.scale_factor())
            };
            let (picture, extent) = match sight {
                Sight::Picture(bitmap, (w, _)) => ((*kind == Media::Picture).then_some(bitmap), w),
                Sight::Loading((w, _)) => (None, w),
                Sight::Missing => {
                    let font = look.font(13., Face::Regular, false);
                    let name = &reply.blocks[row].cells[0].text;
                    (None, ui.font_system().measure(font, name).ceil() + 45.)
                }
            };
            let save = match kind {
                Media::Picture => "Save picture",
                Media::Video => "Save video",
                Media::Audio => "Save audio",
            };
            let buttons = [
                ("doc.on.doc", "Copy picture"),
                ("square.and.arrow.down", save),
            ];
            let start = usize::from(picture.is_none());
            let shown = pick.over(spot);
            let tools = if start == 0 { 64. } else { 36. };
            let left =
                (extent + look.spacing(4.) + reply.blocks[row].inset).min((width - tools).max(0.));
            let clicked = ui
                .row()
                .absolute()
                .left(left)
                .top(if row == 0 { 0. } else { look.spacing(10.) })
                .w(tools)
                .h(34)
                .rounded(look.radius(8.))
                .bg(look.color(PAPER))
                .opacity(if shown { 1. } else { 0. })
                .focus_within(|r| r.opacity(1.))
                .children(|ui| corner(ui, look, true, &buttons[start..]));
            let Some(button) = clicked else { return opened };
            if button + start == 0 {
                if let Some(image) = picture.as_ref().and_then(cpui::ClipboardImage::from_bitmap) {
                    ui.copy_image(image)
                } else {
                    self.s.send(Msg::Activity(ActivityMsg::MediaError))
                }
            } else if let Some(file) = if link.starts_with("data:") {
                nimbeam_core::media_file(&self.t.folder, link)
            } else {
                nimbeam_core::media_path(&self.t.folder, link)
            } && let Some(bytes) = nimbeam_core::read_media(&file)
            {
                self.s.send(Msg::Export(Export {
                    name: crate::folder_name(&file).into(),
                    bytes,
                }))
            } else {
                self.s.send(Msg::Activity(ActivityMsg::MediaError))
            }
            None
        });
        if area.hovered() {
            pick.next_code = Some(spot)
        }
        opened
    }
}
