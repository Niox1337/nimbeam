use super::{
    common::picture_paper,
    theme::{Face, ink},
    widgets::arriving,
};
use crate::*;
use cpui::{Color, FillRule, Path, Sizing, Ui};

/// The cubic curves of one leg of the logo and of the fold between the legs, on a square of 1024.
const LEG: [[f32; 6]; 13] = [
    [398.2, 518.6, 398.2, 518.6, 398.2, 518.6],
    [409.1, 379.0, 425.5, 321.6, 478.5, 298.0],
    [473.9, 288.8, 469.3, 279.7, 464.8, 270.5],
    [450.1, 241.1, 417.8, 224.9, 385.4, 230.8],
    [353.1, 236.6, 328.5, 263.1, 325.0, 295.7],
    [319.9, 342.8, 314.9, 389.9, 309.9, 437.0],
    [295.8, 568.2, 292.3, 600.9, 282.0, 620.0],
    [271.0, 640.4, 249.5, 650.4, 245.3, 652.4],
    [194.6, 676.4, 161.5, 719.7, 166.6, 755.1],
    [171.6, 790.6, 213.4, 808.2, 265.8, 796.9],
    [318.3, 785.6, 366.4, 748.7, 380.1, 709.2],
    [384.2, 697.4, 385.2, 685.5, 386.1, 673.7],
    [390.1, 622.0, 394.2, 570.3, 398.2, 518.6],
];
const FOLD: [[f32; 6]; 9] = [
    [398.2, 518.6, 398.2, 518.6, 398.2, 518.6],
    [409.1, 379.0, 425.5, 321.6, 478.5, 298.0],
    [514.4, 369.7, 550.2, 441.4, 586.1, 513.2],
    [590.3, 521.6, 599.6, 526.2, 608.9, 524.4],
    [618.2, 522.6, 625.1, 514.8, 625.8, 505.4],
    [614.9, 645.0, 598.5, 702.4, 545.5, 726.0],
    [509.6, 654.3, 473.8, 582.6, 437.9, 510.8],
    [433.7, 502.4, 424.4, 497.8, 415.1, 499.6],
    [405.8, 501.4, 398.9, 509.2, 398.2, 518.6],
];

/// The logo in two faint tones in the middle of the page.
fn watermark(ui: &mut Ui<'_>, look: &Look) {
    let ink = look.color(INK);
    let (leg, fold) = if look.dark {
        (0.055, 0.03)
    } else {
        (0.05, 0.028)
    };
    ui.row().absolute().inset(0).children(|ui| {
        ui.canvas(Sizing::FILL, Sizing::FILL).paint(move |p| {
            let (w, h) = p.size();
            let side = (w.min(h) * 0.62).min(380.);
            let mut draw = |curves: &[[f32; 6]], turned: bool, alpha: f32| {
                let at = |x: f32, y: f32| {
                    let turn = if turned { -1. } else { 1. };
                    let along = |v: f32, room: f32| room / 2. + (v - 512.) * turn * side / 1024.;
                    (along(x, w), along(y, h))
                };
                let mut path = Path::new();
                for (i, [a, b, c, d, x, y]) in curves.iter().copied().enumerate() {
                    let ((a, b), (c, d), (x, y)) = (at(a, b), at(c, d), at(x, y));
                    if i == 0 {
                        path.move_to(x, y);
                    } else {
                        path.cubic_to(a, b, c, d, x, y);
                    }
                }
                path.close();
                p.fill_path(
                    &path,
                    FillRule::NonZero,
                    Color {
                        a: ink.a * alpha,
                        ..ink
                    },
                );
            };
            draw(&FOLD, false, fold);
            draw(&LEG, false, leg);
            draw(&LEG, true, leg);
        });
    });
}

pub fn welcome(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let alpha = arriving(ui);
    let paper = picture_paper(s, look);
    let image = s.pictures.image(PictureUse::Welcome);
    let text = s.settings.pictures.welcome_text.as_str();
    let text = &text[..text.floor_char_boundary(text.len().min(1024))];
    ui.column().fill().center().opacity(alpha).children(|ui| {
        if paper.is_none() && image.is_none() {
            watermark(ui, look);
        }
        if image.is_none() && text.is_empty() {
            return;
        }
        let mut sheet = ui.column().items_center().gap(8);
        if let Some(paper) = paper {
            sheet = sheet.bg(paper).rounded(12).p(14)
        }
        sheet.children(|ui| {
            if let Some(image) = image {
                ui.image(image).size(200, 80).alt(NAME);
            }
            if !text.is_empty() {
                ink(ui, look, text, 14., Face::Regular, FAINT, false);
            }
        });
    });
}
