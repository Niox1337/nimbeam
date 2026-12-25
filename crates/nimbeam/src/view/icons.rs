use super::{palettes::Tone, theme::Look};
use cpui::{Color, FillRule, IconName, LineCap, Painter, Path, Rect, StrokeStyle, Ui};

pub fn common_symbol(name: &str) -> Option<IconName> {
    use IconName::*;
    Some(match name {
        "archivebox" => Archive,
        "arrow.clockwise" => Refresh,
        "arrow.counterclockwise" => RotateCcw,
        "arrow.down" => ArrowDown,
        "arrow.down.right.and.arrow.up.left" => Expand,
        "arrow.triangle.merge" => GitMerge,
        "arrow.up" => ArrowUp,
        "arrow.up.right" => ArrowUpRight,
        "arrow.uturn.backward" => Undo,
        "bolt" => Zap,
        "checklist" => Checklist,
        "checkmark" => Check,
        "chevron.down" => ChevronDown,
        "chevron.left" => ChevronLeft,
        "chevron.right" => ChevronRight,
        "chevron.up" => ChevronUp,
        "circle" => Circle,
        "clock" => Clock,
        "creditcard" => CreditCard,
        "doc" => File,
        "doc.on.doc" | "square.on.square" => Copy,
        "dollarsign" => DollarSign,
        "eye" => Eye,
        "folder" => Folder,
        "gearshape" => Gear,
        "globe" => Globe,
        "key" => Key,
        "magnifyingglass" => Search,
        "minus" => Minus,
        "minus.circle" => MinusCircle,
        "paperclip" => Paperclip,
        "pencil" => Edit,
        "pin" => Pin,
        "pin.slash" => PinOff,
        "plus" => Plus,
        "rectangle.split.2x1" => SplitView,
        "sidebar.left" => Sidebar,
        "slider.horizontal.3" => Settings,
        "star" => Star,
        "terminal" => Terminal,
        "trash" => Trash,
        "wand.and.stars" => Sparkle,
        "xmark" => Close,
        _ => return None,
    })
}

fn stroke(p: &mut Painter<'_>, points: &[(f32, f32)], k: f32, w: f32, ink: Color) {
    let mut path = Path::new();
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            path.move_to(x * k, y * k);
        } else {
            path.line_to(x * k, y * k);
        }
    }
    p.stroke_path(&path, StrokeStyle::new(w * k).cap(LineCap::Round), ink);
}
pub fn baton(p: &mut Painter<'_>, size: f32, ink: Color) {
    let k = size / 15.;
    for x in [3., 8., 13.] {
        p.circle(((x * k).round(), (13. * k).round()), 0.55 * k, 1.1 * k, ink)
    }
    stroke(p, &[(13., 1.5), (3.5, 7.)], k, 1.3, ink);
    stroke(p, &[(4.7, 6.3), (3.5, 7.)], k, 3., ink);
}
pub(super) fn draw(p: &mut Painter<'_>, name: &str, side: f32, ink: Color, paper: Color) {
    let k = side / 24.;
    let line = |p: &mut Painter<'_>, points: &[(f32, f32)]| stroke(p, points, k, 2., ink);
    let rect = |x, y, w, h| Rect::new(x * k, y * k, w * k, h * k);
    let border = |p: &mut Painter<'_>, r: Rect| {
        let mut path = Path::new();
        path.rounded_rect(r, 3. * k);
        p.stroke_path(&path, StrokeStyle::new(2. * k), ink)
    };
    match name {
        "ellipsis" => {
            for x in [4.5, 12., 19.5] {
                p.circle((x * k, 12. * k), 0.95 * k, 1.9 * k, ink);
            }
        }
        "square.and.pencil" => {
            line(
                p,
                &[
                    (12., 5.),
                    (5., 5.),
                    (3., 7.),
                    (3., 19.),
                    (5., 21.),
                    (17., 21.),
                    (19., 19.),
                    (19., 12.),
                ],
            );
            line(
                p,
                &[
                    (10., 14.),
                    (11., 10.),
                    (19., 2.),
                    (22., 5.),
                    (14., 13.),
                    (10., 14.),
                ],
            )
        }
        "square.and.arrow.up" => {
            line(
                p,
                &[
                    (7., 9.),
                    (4., 9.),
                    (4., 21.),
                    (20., 21.),
                    (20., 9.),
                    (17., 9.),
                ],
            );
            line(p, &[(7., 7.), (12., 2.), (17., 7.)]);
            line(p, &[(12., 2.), (12., 15.)])
        }
        "arrow.turn.down.right" => {
            line(p, &[(4., 4.), (4., 12.), (6., 14.), (20., 14.)]);
            line(p, &[(15., 9.), (20., 14.), (15., 19.)])
        }
        "banknote" => {
            border(p, rect(2., 5., 20., 14.));
            p.circle((12. * k, 12. * k), 3. * k, 2. * k, ink)
        }
        "checkmark.circle.fill" | "checkmark.square.fill" | "exclamationmark.circle.fill" => {
            p.rounded(
                rect(2., 2., 20., 20.),
                if name == "checkmark.square.fill" {
                    4. * k
                } else {
                    10. * k
                },
                ink,
            );
            if name.starts_with("checkmark") {
                stroke(p, &[(7., 12.), (10.5, 15.5), (17., 8.5)], k, 2.2, paper)
            } else {
                stroke(p, &[(12., 7.), (12., 12.5)], k, 2.2, paper);
                p.circle((12. * k, 17. * k), 0.65 * k, 1.3 * k, paper)
            }
        }
        "exclamationmark.shield" => {
            p.icon(IconName::Shield, rect(0., 0., 24., 24.), ink);
            line(p, &[(12., 7.), (12., 12.)]);
            p.circle((12. * k, 15.5 * k), 0.6 * k, 1.2 * k, ink)
        }
        "pause.circle" => {
            p.icon(IconName::Circle, rect(0., 0., 24., 24.), ink);
            for x in [10., 14.] {
                line(p, &[(x, 9.), (x, 15.)]);
            }
        }
        "person.crop.circle" => {
            p.icon(IconName::Circle, rect(0., 0., 24., 24.), ink);
            p.icon(IconName::User, rect(4., 4., 16., 16.), ink)
        }
        "play.fill" => {
            let mut path = Path::new();
            path.move_to(6. * k, 3. * k)
                .line_to(21. * k, 12. * k)
                .line_to(6. * k, 21. * k)
                .close();
            p.fill_path(&path, FillRule::NonZero, ink)
        }
        "plusminus" => {
            line(p, &[(5., 9.), (19., 9.)]);
            line(p, &[(12., 3.), (12., 15.)]);
            line(p, &[(5., 20.), (19., 20.)])
        }
        "square" => border(p, rect(3., 3., 18., 18.)),
        "star.fill" => {
            let mut path = Path::new();
            for i in 0..10 {
                let angle = (i as f32 * 0.2 - 0.5) * std::f32::consts::PI;
                let r = if i % 2 == 0 { 11.5 } else { 5.7 };
                let (x, y) = ((12. + r * angle.cos()) * k, (12. + r * angle.sin()) * k);
                if i == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
            path.close();
            p.fill_path(&path, FillRule::NonZero, ink)
        }
        "stop.fill" => p.rounded(rect(4., 4., 16., 16.), 3. * k, ink),
        "yensign" => {
            line(p, &[(5., 3.), (12., 12.), (19., 3.)]);
            line(p, &[(12., 12.), (12., 21.)]);
            for y in [12., 16.] {
                line(p, &[(6., y), (18., y)])
            }
        }
        _ => {}
    }
}

pub fn symbol_box(name: &str, size: f32) -> f32 {
    ((size + if name == "orchestra" { 0. } else { 2. }) * 0.5).ceil() * 2.
}
pub fn symbol(ui: &mut Ui<'_>, look: &Look, name: &str, size: f32, tone: Tone) {
    let side = symbol_box(name, size);
    let ink = look.color(tone);
    if let Some(icon) = common_symbol(name) {
        ui.icon(icon).size(side).text_color(ink);
    } else {
        ui.canvas(side, side).pointer_events_none().paint(|p| {
            if name == "orchestra" {
                baton(p, size, ink)
            } else {
                draw(p, name, side, ink, look.color(super::palettes::PAPER))
            }
        });
    }
}
