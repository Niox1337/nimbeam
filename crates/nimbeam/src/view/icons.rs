use super::{palettes::Tone, theme::Look};
use cpui::{Color, FillRule, IconName, LineCap, LineJoin, Painter, Path, Rect, StrokeStyle, Ui};

pub fn common_symbol(name: &str) -> Option<IconName> {
    use IconName::*;
    Some(match name {
        "archivebox" => Archive,
        "tablecells" => Table,
        "info.circle" => Info,
        "arrow.clockwise" => Refresh,
        "arrow.counterclockwise" => RotateCcw,
        "arrow.down" => ArrowDown,
        "arrow.down.right.and.arrow.up.left" => Shrink,
        "arrow.up.left.and.arrow.down.right" => Expand,
        "arrow.triangle.branch" => GitBranch,
        "arrow.triangle.merge" => GitMerge,
        "arrow.up" => ArrowUp,
        "arrow.up.right" => ArrowUpRight,
        "arrow.uturn.backward" => Undo,
        "bookmark" => Bookmark,
        "checklist" => Checklist,
        "checkmark" => Check,
        "checkmark.shield" => ShieldCheck,
        "chevron.down" => ChevronDown,
        "chevron.left" => ChevronLeft,
        "chevron.right" => ChevronRight,
        "chevron.up" => ChevronUp,
        "circle" => Circle,
        "curlybraces" => Code,
        "clock" => Clock,
        "creditcard" => CreditCard,
        "doc" => FileText,
        "doc.on.doc" | "square.on.square" => Copy,
        "dollarsign" => DollarSign,
        "eye" => Eye,
        "eye.slash" => EyeOff,
        "folder" => Folder,
        "folder.open" => FolderOpen,
        "gearshape" => Gear,
        "globe" => Globe,
        "key" => Key,
        "link" => Link,
        "magnifyingglass" => Search,
        "medal" => Award,
        "mic" => Mic,
        "minus" => Minus,
        "minus.circle" => MinusCircle,
        "paperclip" => Paperclip,
        "pencil" => Edit,
        "photo" => Image,
        "music" => MusicNote,
        "video" => PlaySquare,
        "pin" => Pin,
        "pin.slash" => PinOff,
        "person.2" => Users,
        "play" => Play,
        "plus" => Plus,
        "quote" => Quote,
        "rectangle.split.2x1" => SplitView,
        "server" => Server,
        "sidebar.left" => Sidebar,
        "slider.horizontal.3" => Settings,
        "square.and.arrow.down" => Download,
        "star" => Star,
        "terminal" => Terminal,
        "text.bubble" => MessageSquare,
        "trash" => Trash,
        "wand.and.stars" => Sparkle,
        "wrench" => Wrench,
        "xmark" => Close,
        "Maximize" => WindowMaximize,
        "Restore" => WindowRestore,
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
        "allow" | "deny" => {
            let lines: &[&[(f32, f32)]] = if name == "allow" {
                &[&[(5., 12.6), (9.8, 17.2), (19., 7.2)]]
            } else {
                &[&[(6.8, 6.8), (17.2, 17.2)], &[(17.2, 6.8), (6.8, 17.2)]]
            };
            for points in lines {
                let mut path = Path::new();
                path.move_to(points[0].0 * k, points[0].1 * k);
                for (x, y) in &points[1..] {
                    path.line_to(x * k, y * k);
                }
                let style = StrokeStyle::new(2.4 * k)
                    .cap(LineCap::Round)
                    .join(LineJoin::Round);
                p.stroke_path(&path, style, ink);
            }
        }
        "chart.bar" => {
            for (x, y) in [(2., 12.), (9., 3.), (16., 8.)] {
                p.rounded(rect(x, y, 5., 21. - y), k, ink)
            }
        }
        "gauge" => {
            let mut arc = Path::new();
            arc.arc(
                (12. * k, 14. * k),
                9. * k,
                std::f32::consts::PI * 0.9,
                std::f32::consts::PI * 2.1,
            );
            p.stroke_path(&arc, StrokeStyle::new(2. * k).cap(LineCap::Round), ink);
            line(p, &[(12., 14.), (15.5, 9.5)]);
        }
        "iphone" => {
            border(p, rect(6., 2., 12., 20.));
            line(p, &[(10.8, 18.), (13.2, 18.)]);
        }
        "desktop" => {
            border(p, rect(2.5, 4., 19., 12.5));
            line(p, &[(12., 16.5), (12., 20.5)]);
            line(p, &[(8., 20.5), (16., 20.5)]);
        }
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
        "checkmark.circle.fill"
        | "checkmark.square.fill"
        | "exclamationmark.circle.fill"
        | "xmark.circle.fill" => {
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
            } else if name.starts_with("xmark") {
                stroke(p, &[(8.2, 8.2), (15.8, 15.8)], k, 2.2, paper);
                stroke(p, &[(15.8, 8.2), (8.2, 15.8)], k, 2.2, paper)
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
    symbol_in(ui, look, name, size, look.foreground(tone))
}
pub fn symbol_in(ui: &mut Ui<'_>, look: &Look, name: &str, size: f32, ink: Color) {
    let side = symbol_box(name, size);
    ui.canvas(side, side).pointer_events_none().paint(|p| {
        if let Some(icon) = common_symbol(name) {
            p.icon(icon, Rect::new(0., 0., side, side), ink)
        } else if name == "orchestra" {
            baton(p, size, ink)
        } else {
            draw(p, name, side, ink, look.color(super::palettes::PAPER))
        }
    });
}
