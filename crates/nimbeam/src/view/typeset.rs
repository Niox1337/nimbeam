use super::{palettes::*, theme::Look};
use cpui::{Color, FillRule, Font, FontSystem, LineCap, Painter, Path, Rect, Stroke, StrokeStyle};
use cpui_render::{Frame, Renderer};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};
use winc_preview::markdown::{Block, Inline, Run, Style};
use winc_typeset::{Colors, Cx, Env, Item, Memo, Out};

/// The width that no formula reaches.
const WIDE: f32 = 8192.;
const KEPT: usize = 512;

/// A formula or a diagram that is laid out. A formula inside a line has its origin at the left end
/// of its baseline, everything else at the top left.
#[derive(Default)]
pub struct Drawing {
    /// The items and the ascent of the font of each text.
    items: Vec<(Item, f32)>,
    origin: (f32, f32),
    pub width: f32,
    pub height: f32,
    /// The room that a formula inside a line needs around its baseline, if it is higher than text.
    pub above: f32,
    pub below: f32,
}
impl Drawing {
    pub fn png(self: &Rc<Self>, look: &Look) -> Option<Vec<u8>> {
        struct Picture(Rc<Drawing>);
        impl cpui::App for Picture {
            fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
                ui.canvas(self.0.width, self.0.height)
                    .paint(|p| self.0.paint(p, (0., 0.), 1., None));
            }
        }
        let (w, h) = (self.width.ceil().max(1.), self.height.ceil().max(1.));
        let scale = (2_000_000. / (w * h)).sqrt().min(2.).min(8192. / w.max(h));
        let mut target = cpui::Offscreen::with_fonts(w, h, scale, &look.fonts).ok()?;
        let mut context = cpui::Context::new(look.theme());
        context.frame(&mut target, &mut Picture(self.clone()));
        let image = target.snapshot();
        let rgba: Vec<_> = image
            .pixels
            .iter()
            .flat_map(|p| (p << 8 | 255).to_be_bytes())
            .collect();
        Some(cpui_render::png::encode(image.width, image.height, &rgba))
    }

    /// Draws at `k` times the size, all in `ink` if it is given.
    pub fn paint(&self, p: &mut Painter<'_>, at: (f32, f32), k: f32, ink: Option<Color>) {
        let (left, top) = self.origin;
        let place = |x: f32, y: f32| (at.0 + (x - left) * k, at.1 + (y - top) * k);
        let area = |r: &Rect| {
            let (x, y) = place(r.x, r.y);
            Rect::new(x, y, r.w * k, r.h * k)
        };
        for (item, ascent) in &self.items {
            match item {
                Item::Text {
                    x,
                    baseline,
                    text,
                    font,
                    color,
                    ..
                } => {
                    let mut font = *font;
                    font.size *= k;
                    let at = place(*x, baseline - ascent);
                    p.text(font, at, &**text, ink.unwrap_or(*color))
                }
                Item::Fill {
                    rect,
                    color,
                    radius,
                } => p.rounded(area(rect), radius * k, ink.unwrap_or(*color)),
                Item::Corners { rect, color, radii } => {
                    p.rounded(area(rect), radii.map(|r| r * k), ink.unwrap_or(*color))
                }
                Item::Path {
                    strokes,
                    width,
                    color,
                    ..
                } => {
                    let color = ink.unwrap_or(*color);
                    let mut path = Path::new();
                    for stroke in strokes.iter() {
                        match *stroke {
                            Stroke::Line(x0, y0, x1, y1) => {
                                let ((x0, y0), (x1, y1)) = (place(x0, y0), place(x1, y1));
                                path.move_to(x0, y0).line_to(x1, y1);
                            }
                            Stroke::Circle(x, y, r) => {
                                p.circle(place(x, y), r * k, width * k, color)
                            }
                            Stroke::Arc(x, y, r, from, to) => {
                                let start = place(x + r * from.cos(), y + r * from.sin());
                                path.move_to(start.0, start.1)
                                    .arc(place(x, y), r * k, from, to);
                            }
                            _ => {}
                        }
                    }
                    let style = StrokeStyle::new(width * k).cap(LineCap::Round);
                    p.stroke_path(&path, style, color)
                }
                Item::Polygon { points, color, .. } => {
                    let mut path = Path::new();
                    for (i, &(x, y)) in points.iter().enumerate() {
                        let (x, y) = place(x, y);
                        if i == 0 {
                            path.move_to(x, y);
                        } else {
                            path.line_to(x, y);
                        }
                    }
                    path.close();
                    p.fill_path(&path, FillRule::NonZero, ink.unwrap_or(*color))
                }
                _ => {}
            }
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
enum Key {
    Formula(String, u32),
    Display(String, u32),
    Diagram(String, u32, u32, String),
}
struct Setter {
    renderer: Renderer,
    revision: u64,
    kept: HashMap<Key, Rc<Drawing>>,
}
thread_local! {
    static SETTER: RefCell<Option<Setter>> = const { RefCell::new(None) };
}
fn drawing(
    fonts: &FontSystem,
    key: Key,
    mut lay: impl FnMut(&mut Frame<'_>) -> Drawing,
) -> Rc<Drawing> {
    SETTER.with_borrow_mut(|slot| {
        if slot.as_ref().is_none_or(|s| s.revision != fonts.revision()) {
            let paper = Color::hex(0xffffff);
            let Ok(mut renderer) = Renderer::offscreen(1., 1., 1., paper) else {
                return Rc::default();
            };
            renderer.set_font_system(fonts.clone());
            *slot = Some(Setter {
                renderer,
                revision: fonts.revision(),
                kept: HashMap::new(),
            })
        }
        let Some(setter) = slot else {
            return Rc::default();
        };
        if let Some(found) = setter.kept.get(&key) {
            return found.clone();
        }
        if setter.kept.len() >= KEPT {
            setter.kept.clear()
        }
        let mut out = Drawing::default();
        setter.renderer.draw(|frame| out = lay(frame));
        let out = Rc::new(out);
        setter.kept.insert(key, out.clone());
        out
    })
}

struct Paper {
    ink: Color,
    soft: Color,
    accent: Color,
    surface: Color,
    dark: bool,
}
/// The items of a block with their ascents, and its height.
fn block(
    frame: &mut Frame<'_>,
    block: &Block,
    font: Font,
    width: f32,
    paper: &Paper,
) -> (Vec<(Item, f32)>, f32) {
    let mut out = Out::default();
    let flow = Cx {
        frame,
        base: font.size,
        prose: font.kind,
        token: &|_| paper.ink,
        surface: paper.surface,
        accent: paper.accent,
        colors: Colors::new(paper.ink, paper.soft, paper.accent, paper.dark),
        dark: paper.dark,
        images: &HashMap::new(),
        image_path: &|_| None,
        wanted: Vec::new(),
        memo: &mut Memo::default(),
        toggled: &HashSet::new(),
        text: String::new(),
        chars: 0,
        raw: None,
        cell: None,
        preedit: false,
        line_numbers: false,
        code_wrap: true,
        tall: f32::INFINITY,
        repeat: 0,
        toggles: HashMap::new(),
        bleed: (0., 0.),
        heading_number: None,
    }
    .block(
        block,
        0.,
        0.,
        width,
        Env {
            color: paper.ink,
            depth: 0,
        },
        &mut out,
    );
    let items = out.items.into_iter().map(|item| {
        let ascent = match &item {
            Item::Text { font, .. } => frame.metrics(*font).ascent,
            _ => 0.,
        };
        (item, ascent)
    });
    (items.collect(), flow.height)
}
const INKED: Paper = Paper {
    ink: Color::hex(0),
    soft: Color::hex(0),
    accent: Color::hex(0),
    surface: Color::hex(0xffffff),
    dark: false,
};

/// A formula inside a line of text.
pub fn formula(fonts: &FontSystem, tex: &str, font: Font) -> Rc<Drawing> {
    let key = Key::Formula(tex.to_owned(), font.size.to_bits());
    drawing(fonts, key, |frame| {
        // The letter behind the formula tells where it ends.
        let line = |tex: &str| {
            let run = |end, flags| Run {
                end,
                style: Style {
                    flags,
                    ..Style::default()
                },
            };
            let mut runs = vec![run(tex.len(), Style::MATH), run(tex.len() + 1, 0)];
            if tex.is_empty() {
                runs.remove(0);
            }
            Block::Paragraph(Inline {
                text: format!("{tex}x"),
                runs,
                ..Inline::default()
            })
        };
        let set = |frame: &mut Frame<'_>, tex: &str| {
            let (mut items, height) = block(frame, &line(tex), font, WIDE, &INKED);
            let end = items
                .iter()
                .rposition(|(item, _)| matches!(item, Item::Text { .. }));
            let end = match end.map(|i| items.remove(i)) {
                Some((Item::Text { x, baseline, .. }, _)) => (x, baseline),
                _ => (0., 0.),
            };
            (items, height, end)
        };
        let (_, plain, (_, usual)) = set(frame, "");
        let (items, height, (width, baseline)) = set(frame, tex);
        let higher = |own: f32, usual: f32| if own > usual + 0.01 { own } else { 0. };
        Drawing {
            items,
            origin: (0., baseline),
            width,
            height,
            above: higher(baseline, usual),
            below: higher(height - baseline, plain - usual),
        }
    })
}
/// A formula on its own lines.
pub fn display(fonts: &FontSystem, tex: &str, font: Font) -> Rc<Drawing> {
    let key = Key::Display(tex.to_owned(), font.size.to_bits());
    drawing(fonts, key, |frame| {
        let math = Block::Math(tex.to_owned(), 0);
        let (mut items, height) = block(frame, &math, font, WIDE, &INKED);
        items.retain(|(item, _)| !matches!(item, Item::Spot { .. }));
        let left = items.iter().map(|(item, _)| item.span_x().0);
        let left = left.fold(WIDE / 2., f32::min);
        Drawing {
            items,
            origin: (left, 0.),
            width: WIDE - 2. * left,
            height,
            ..Drawing::default()
        }
    })
}
pub fn diagram(
    fonts: &FontSystem,
    look: &Look,
    source: &str,
    font: Font,
    width: f32,
) -> Rc<Drawing> {
    let paper = Paper {
        ink: look.color(INK),
        soft: look.color(SOFT),
        accent: look.foreground(ACCENT),
        surface: look.color(PAPER),
        dark: look.dark,
    };
    let colors = format!("{:?}", (paper.ink, paper.soft, paper.accent, paper.surface));
    let key = Key::Diagram(
        source.to_owned(),
        font.size.to_bits(),
        width.to_bits(),
        colors,
    );
    drawing(fonts, key, |frame| {
        let code = Block::Code {
            lang: "mermaid".into(),
            text: source.to_owned(),
            map: Default::default(),
        };
        let (items, height) = block(frame, &code, font, width, &paper);
        let width = items.iter().fold(width, |w, (item, _)| match item {
            Item::Code { rect, .. } => w.max(rect.w),
            _ => w,
        });
        Drawing {
            items,
            width,
            height,
            ..Drawing::default()
        }
    })
}
