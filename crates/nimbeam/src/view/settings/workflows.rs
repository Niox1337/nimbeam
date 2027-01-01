use crate::view::{
    menus::{effort_label, model_label, shown_model},
    settings_sections::{setting_row, switch_row},
    theme::{Face, caption, ink},
    usage::{meter_note, meter_row, right_aligned},
    widgets::*,
};
use crate::*;
use cpui::{FillRule, Key, Path, Rect, Response, Sizing, StrokeStyle, Ui, accesskit::Role};
use nimbeam_core::{
    Agent, Aspect, Choice, Link, Member, RANKINGS_URL, RankedModel, Step, Workflow,
};
use nimbeam_locale::{t, tr};
use std::collections::HashMap;

/// The length of an arrowhead.
const ARROW: f32 = 9.;

/// The gap between two dots of the canvas.
const DOTS: f32 = 24.;

/// The workflows of the user: a bar with the open one above its canvas.
pub fn workflow_page(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let Some(w) = s.workflow() else {
        ui.column().fill().center().children(|ui| {
            ui.row().children(|ui| {
                let r = add_item(ui, look, t!("New workflow"));
                on(s, r, || Msg::Flow(FlowMsg::Add))
            })
        });
        return;
    };
    ui.column().fill().children(|ui| {
        let ranks = bar(ui, s, look, w);
        ui.row().w_fill().h(1).bg(look.color(LINE)).children(|_| {});
        canvas(ui, s, look, w);
        // Above the canvas for a screen reader, which finds the last control at a point.
        if s.flow.menu == Some(FlowMenu::Ranks) && s.flow.step.is_none() {
            let at = right_aligned(ranks, RANKS_W);
            menu_at(ui, s, look, at, RANKS_W, |ui| {
                ranked(ui, s, look, None, |choice| {
                    Msg::Flow(FlowMsg::AddRanked(choice))
                })
            })
        }
    });
    if let Some(step) = &s.flow.step {
        step_popup(ui, s, look, step)
    }
}

/// Gives the place of the button that opens the ranked models.
fn bar(ui: &mut Ui<'_>, s: &State, look: &Look, w: &Workflow) -> Rect {
    let pad = column_pad(look, 0., 0., 0.);
    let row = ui
        .row()
        .w_fill()
        .h(44)
        .pl(pad.left - 8.)
        .pr(pad.right)
        .gap(look.spacing(4.))
        .items_center();
    row.children(|ui| {
        let open = s.flow.menu == Some(FlowMenu::List);
        let r = menu_item(ui, look, open, 8.)
            .w(Sizing::Fit)
            .h(28)
            .gap(6)
            .children(|ui| {
                ui.row().max_w(240).children(|ui| {
                    caption(ui, look, &w.name, 13., Face::Medium, INK);
                });
                symbol(ui, look, "chevron.down", 10., FAINT);
                action(ui, &t!("Workflow, {name}", name = w.name), open, 28.)
            });
        on(s, r, || Msg::Flow(FlowMsg::Menu(Some(FlowMenu::List))));
        if open {
            menu_at(ui, s, look, r.rect(), 240., |ui| {
                for (i, w) in s.settings.workflows.iter().enumerate() {
                    let r = ui.key(i, |ui| {
                        menu_row(ui, look, false).children(|ui| {
                            menu_text(ui, look, &w.name, INK, Face::Regular);
                            menu_check(ui, look, i == s.flow.at);
                            action(ui, &w.name, i == s.flow.at, MENU_H)
                        })
                    });
                    on(s, r, || Msg::Flow(FlowMsg::Show(i)))
                }
                let r = add_item(ui, look, t!("Add"));
                on(s, r, || Msg::Flow(FlowMsg::Add))
            })
        }
        let r = icon_button(ui, look, "pencil", t!("Rename workflow"));
        on(s, r, || Msg::Flow(FlowMsg::Menu(Some(FlowMenu::Name))));
        if s.flow.menu == Some(FlowMenu::Name) {
            menu_at(ui, s, look, r.rect(), 260., |ui| {
                let r = text_box(ui, look, t!("Name"), &s.flow.typed, 1, |text| {
                    s.send(Msg::Flow(FlowMsg::Name(text)))
                });
                claim(ui, s, &r, Focus::Menu("flow"));
                if r.submitted() {
                    s.send(Msg::Flow(FlowMsg::SaveName))
                }
            })
        }
        let r = icon_button(ui, look, "trash", t!("Remove workflow"));
        on(s, r, || {
            if s.settings.prefs.confirm_delete {
                Msg::Preference(Preference::Ask(Confirmation::Workflow))
            } else {
                Msg::Flow(FlowMsg::Remove)
            }
        });
        ui.row().w(Sizing::FILL).pl(8).children(|ui| {
            if !w.steps.is_empty()
                && let Some(problem) = w.problem()
            {
                caption(ui, look, tr(problem), 12., Face::Regular, FAULT).w_fill();
            }
        });
        if s.flow.can_undo(w) {
            ui.key("undo", |ui| {
                let alpha = arriving(ui);
                ui.row().opacity(alpha).children(|ui| {
                    let r = icon_button(ui, look, "arrow.uturn.backward", t!("Undo"));
                    on(s, r, || Msg::Flow(FlowMsg::Undo))
                })
            })
        }
        let r = icon_button(
            ui,
            look,
            "arrow.up.left.and.arrow.down.right",
            t!("Show all steps"),
        );
        on(s, r, || Msg::Flow(FlowMsg::Fit));
        let open = s.flow.menu == Some(FlowMenu::Ranks) && s.flow.step.is_none();
        let r = toggle(ui, look, "medal", t!("Add step by model"), open, SOFT);
        let ranks = r.rect();
        on(s, r, || Msg::Flow(FlowMsg::Menu(Some(FlowMenu::Ranks))));
        let r = icon_button(ui, look, "plus", t!("Add step"));
        on(s, r, || Msg::Flow(FlowMsg::AddStep));
        ranks
    })
}

/// How far a way back keeps from the steps.
const ASIDE: f32 = 24.;
/// How far below the other links a way back leaves and enters a step.
const LOWER: f32 = 16.;

/// The curve of a link in the space of the steps.
struct Wire {
    from: (f32, f32),
    to: (f32, f32),
    /// How low a way back runs.
    low: Option<f32>,
}

impl Wire {
    fn new(from: (f32, f32), to: (f32, f32)) -> Self {
        Self {
            from,
            to,
            low: None,
        }
    }

    /// A way back, which runs below the steps it passes.
    fn back(from: (f32, f32), to: (f32, f32), places: &HashMap<u64, (f32, f32)>) -> Self {
        let passed = |(x, _): &&(f32, f32)| *x < from.0 + ASIDE && *x + STEP_W > to.0 - ASIDE;
        let bottom = places.values().filter(passed).map(|(_, y)| y + STEP_H);
        let bottom = bottom.fold(from.1.max(to.1), f32::max);
        Self {
            from: (from.0, from.1 + LOWER),
            to: (to.0, to.1 + LOWER),
            low: Some(bottom + ASIDE),
        }
    }

    fn pull(&self) -> f32 {
        ((self.to.0 - self.from.0) / 2.).abs().max(40.)
    }

    /// The curve, with its points moved by `at`.
    fn path(&self, at: impl Fn(f32, f32) -> (f32, f32)) -> Path {
        let mut path = Path::new();
        let (x, y) = at(self.from.0, self.from.1);
        path.move_to(x, y);
        self.curves(|a, b, c| {
            let (a, b, c) = (at(a.0, a.1), at(b.0, b.1), at(c.0, c.1));
            path.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
        });
        path
    }

    fn curves(&self, mut curve: impl FnMut((f32, f32), (f32, f32), (f32, f32))) {
        let from = self.from;
        let to = (self.to.0 - ARROW + 1., self.to.1);
        let Some(low) = self.low else {
            let pull = self.pull();
            // The middle of the curve lies between the steps, although it ends at the arrow.
            let near = self.to.0 - pull + (ARROW - 1.) / 3.;
            curve((from.0 + pull, from.1), (near, to.1), to);
            return;
        };
        let (right, left) = (from.0 + ASIDE, self.to.0 - ASIDE);
        let round = 20.;
        let (down, up) = (
            ((low - from.1) / 2.).min(round),
            ((low - to.1) / 2.).min(round),
        );
        curve((right, from.1), (right, from.1), (right, from.1 + down));
        let side = (right, low - down);
        curve(side, side, side);
        curve((right, low), (right, low), (right - round, low));
        let side = (left + round, low);
        curve(side, side, side);
        curve((left, low), (left, low), (left, low - up));
        let side = (left, to.1 + up);
        curve(side, side, side);
        curve((left, to.1), (left, to.1), to);
    }

    fn middle(&self) -> (f32, f32) {
        (
            (self.from.0 + self.to.0) / 2.,
            self.low.unwrap_or((self.from.1 + self.to.1) / 2.),
        )
    }

    /// The box around the curve.
    fn bounds(&self) -> Rect {
        let (from, to) = (self.from, self.to);
        let aside = if self.low.is_some() {
            ASIDE
        } else {
            self.pull()
        };
        let left = from.0.min(to.0 - aside);
        let right = to.0.max(from.0 + aside);
        let top = from.1.min(to.1);
        let bottom = self.low.unwrap_or(from.1.max(to.1));
        Rect::new(left, top - 1., right - left, bottom - top + 2.)
    }
}

fn meet(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn wires<'a>(
    w: &'a Workflow,
    flow: &'a FlowState,
    places: &HashMap<u64, (f32, f32)>,
) -> Vec<(&'a Link, bool, Wire)> {
    let end = |id| places.get(&id).map(|(x, y)| (x + STEP_W, y + STEP_H / 2.));
    let start = |id| places.get(&id).map(|(x, y)| (*x, y + STEP_H / 2.));
    let mut wires: Vec<_> = w
        .links
        .iter()
        .zip(w.loops())
        .filter_map(|(link, back)| {
            let (from, to) = (end(link.from)?, start(link.to)?);
            let wire = if back || to.0 <= from.0 {
                Wire::back(from, to, places)
            } else {
                Wire::new(from, to)
            };
            Some((link, back, wire))
        })
        .collect();
    if let Some(edit) = &flow.link
        && !w
            .links
            .iter()
            .any(|l| l.from == edit.link.from && l.to == edit.link.to)
        && let (Some(from), Some(to)) = (end(edit.link.from), start(edit.link.to))
    {
        wires.push((&edit.link, true, Wire::back(from, to, places)))
    }
    wires
}

/// Split long diagonals so the space beside the curve stays available.
fn curve_boxes(out: &mut Vec<Rect>, points: [(f32, f32); 4], depth: u8) {
    let [a, b, c, d] = points;
    let span = |v: [f32; 4]| {
        let min = v.into_iter().fold(f32::MAX, f32::min);
        (min, v.into_iter().fold(f32::MIN, f32::max) - min)
    };
    let (left, w) = span([a.0, b.0, c.0, d.0]);
    let (top, h) = span([a.1, b.1, c.1, d.1]);
    if depth == 0 || w <= ASIDE || h <= ASIDE {
        out.push(Rect::new(left, top, w, h));
        return;
    }
    let half = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
    let (ab, bc, cd) = (half(a, b), half(b, c), half(c, d));
    let (abc, bcd) = (half(ab, bc), half(bc, cd));
    let mid = half(abc, bcd);
    curve_boxes(out, [a, ab, abc, mid], depth - 1);
    curve_boxes(out, [mid, bcd, cd, d], depth - 1)
}

/// The nearest free grid position lies at the centre or beside an occupied edge.
pub(crate) fn free_place(w: &Workflow, x: i64, y: i64, flow: &FlowState) -> (i64, i64) {
    let places: HashMap<_, _> = w.steps.iter().map(|s| (s.id, flow.place(s))).collect();
    let mut occupied = Vec::new();
    for &(left, top) in places.values() {
        occupied.push(Rect::new(left, top, STEP_W, STEP_H).inset(-18., 0.))
    }
    for (link, back, wire) in wires(w, flow, &places) {
        let mut start = wire.from;
        wire.curves(|a, b, c| {
            curve_boxes(&mut occupied, [start, a, b, c], 6);
            start = c
        });
        let count = usize::from(link.session && !back)
            + usize::from(link.subagents > 0)
            + usize::from(!link.instructions.trim().is_empty());
        occupied.push(mark_rect(wire.middle(), flow.zoom < 0.7, back, count).0)
    }
    let floor = |v: f32| ((v / GRID).floor() * GRID) as i64;
    let mut rows = vec![y];
    for r in &mut occupied {
        *r = r.inset(-ASIDE, -GRID);
        rows.extend([floor(r.y - STEP_H), -floor(-r.bottom())]);
    }
    rows.sort_unstable_by_key(|b| (b.abs_diff(y), *b));
    rows.dedup();
    occupied.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    let mut best = (x, y);
    let mut distance = f32::INFINITY;
    for b in rows {
        let dy = b.abs_diff(y) as f32;
        if dy >= distance {
            break;
        }
        let across = |r: &&Rect| r.y < b as f32 + STEP_H && r.bottom() > b as f32;
        let mut right = x;
        for r in occupied.iter().filter(across) {
            if (right as f32) < r.right() && right as f32 + STEP_W > r.x {
                right = -floor(-r.right())
            }
        }
        let mut left = x;
        for r in occupied.iter().rev().filter(across) {
            if (left as f32) < r.right() && left as f32 + STEP_W > r.x {
                left = floor(r.x - STEP_W)
            }
        }
        for a in [left, right] {
            let d = (a.abs_diff(x) as f32).hypot(dy);
            if d < distance {
                best = (a, b);
                distance = d
            }
        }
    }
    best
}

fn canvas(ui: &mut Ui<'_>, s: &State, look: &Look, w: &Workflow) {
    let flow = &s.flow;
    let zoom = flow.zoom;
    let places: HashMap<_, _> = w.steps.iter().map(|s| (s.id, flow.place(s))).collect();
    let wires = wires(w, flow, &places);
    let end = |id| places.get(&id).map(|(x, y)| (x + STEP_W, y + STEP_H / 2.));
    let loose = match flow.held {
        Some(Held::Wire { from, x, y, .. }) => {
            end(from).map(|from| Wire::new(from, flow.inside(x, y)))
        }
        _ => None,
    };
    let (line, soft, accent) = (look.color(LINE), look.color(FAINT), look.color(ACCENT));
    ui.stack().fill().overflow_hidden().children(|ui| {
        let ground = ui
            .canvas(Sizing::FILL, Sizing::FILL)
            .aria_role(Role::Canvas)
            .aria_label(t!("Steps of {name}", name = w.name))
            .paint(|p| {
                let (width, height) = p.size();
                let gap = (DOTS * zoom * if zoom < 0.7 { 2. } else { 1. }).round();
                let mut y = flow.pan.1.rem_euclid(gap);
                while y < height {
                    let mut x = flow.pan.0.rem_euclid(gap);
                    while x < width {
                        p.rect(Rect::new(x - 0.75, y - 0.75, 1.5, 1.5), line);
                        x += gap
                    }
                    y += gap
                }
                let seen = visible(flow, width, height);
                let at = |x, y| (x * zoom + flow.pan.0, y * zoom + flow.pan.1);
                let all = wires
                    .iter()
                    .map(|(l, back, w)| (w, *back, *back && l.rounds == 0, l.session));
                let loose = loose.iter().map(|w| (w, true, true, false));
                for (wire, back, open, session) in all.chain(loose) {
                    if !meet(wire.bounds(), seen) {
                        continue;
                    }
                    let color = if back { accent } else { soft };
                    let width = if session { 3. } else { 1.75 };
                    let style = StrokeStyle::new(width * zoom.max(0.7));
                    let dashes = [5., 4.];
                    let style = if open { style.dash(&dashes, 0.) } else { style };
                    p.stroke_path(&wire.path(at), style, color);
                    let tip = wire.to;
                    let head_scale = zoom.max(0.78) / zoom;
                    let half = (if session { 6. } else { 4.5 }) * head_scale;
                    let mut head = Path::new();
                    let points = [
                        (tip.0, tip.1),
                        (tip.0 - ARROW * head_scale, tip.1 - half),
                        (tip.0 - ARROW * head_scale, tip.1 + half),
                    ];
                    for (k, (x, y)) in points.into_iter().enumerate() {
                        let (x, y) = at(x, y);
                        if k == 0 {
                            head.move_to(x, y);
                        } else {
                            head.line_to(x, y);
                        }
                    }
                    head.close();
                    p.fill_path(&head, FillRule::NonZero, color)
                }
            });
        let area = ground.rect();
        ui.stack()
            .absolute()
            .inset(0)
            .scale(zoom)
            .translate(flow.pan.0, flow.pan.1)
            .children(|ui| {
                let seen = visible(flow, area.w, area.h);
                for (link, back, wire) in &wires {
                    let (x, y) = wire.middle();
                    if meet(Rect::new(x - 24., y - 12., 48., 24.), seen) {
                        ui.key((link.from, link.to), |ui| {
                            link_mark(ui, s, look, w, link, (x, y), *back)
                        })
                    }
                }
                for step in &w.steps {
                    let (x, y) = flow.place(step);
                    if meet(Rect::new(x - 12., y, STEP_W + 24., STEP_H), seen) {
                        ui.key(step.id, |ui| {
                            let joined = w.links.iter().any(|l| l.to == step.id);
                            step_card(ui, s, look, step, (x, y), area, joined)
                        })
                    }
                }
            });
        if w.steps.is_empty()
            && let Some(problem) = w.problem()
        {
            let alpha = arriving(ui);
            ui.row()
                .absolute()
                .inset(0)
                .center()
                .opacity(alpha)
                .children(|ui| {
                    caption(ui, look, tr(problem), 13., Face::Regular, FAULT);
                });
        }
        hands(ui, s, &ground)
    })
}

/// The part of the steps that the canvas shows.
fn visible(flow: &FlowState, width: f32, height: f32) -> Rect {
    let (x, y) = flow.inside(0., 0.);
    Rect::new(x, y, width / flow.zoom, height / flow.zoom)
}

/// Follows the pointer and the wheel on the canvas.
fn hands(ui: &mut Ui<'_>, s: &State, ground: &Response) {
    let area = ground.rect();
    if area.w > 0. && s.flow.size != (area.w, area.h) || !s.flow.fitted && s.flow.size.0 > 0. {
        s.send(Msg::Flow(FlowMsg::Size(area.w, area.h)))
    }
    if let Some(pinch) = ui.pinch_on(ground) {
        let (x, y) = pinch.center;
        s.send(Msg::Flow(FlowMsg::Zoom(pinch.factor, x, y)))
    }
    let input = ui.input();
    let (pressed, released, cancel) = (input.pressed, input.released, input.cancel);
    let (by_x, by_y) = (input.scroll_x, input.scroll);
    if s.flow.held.is_some() && (cancel || ui.take_key(Key::Escape)) {
        s.send(Msg::Flow(FlowMsg::Drop));
        return;
    }
    let Some((x, y)) = ui.pointer() else { return };
    let (x, y) = (x - area.x, y - area.y);
    let over = (0. ..area.w).contains(&x) && (0. ..area.h).contains(&y);
    let covered = s.flow.step.is_some() || s.flow.menu.is_some() || s.flow.link.is_some();
    if over && !covered && s.page.confirm.is_none() && (by_x != 0. || by_y != 0.) {
        s.send(Msg::Flow(FlowMsg::Pan(-by_x, -by_y)))
    }
    match s.flow.held {
        None if pressed && ground.pressed() => {
            s.send(Msg::Flow(FlowMsg::Hold(Held::Canvas { x, y })))
        }
        None => {}
        Some(held) => {
            if let Held::Wire { moved: false, .. } = held
                && !ui.input().down
                && !released
            {
                return;
            }
            s.send(Msg::Flow(FlowMsg::Move(x, y)));
            if released {
                s.send(Msg::Flow(FlowMsg::Release))
            }
        }
    }
}

fn mark_rect((x, y): (f32, f32), compact: bool, back: bool, count: usize) -> (Rect, f32) {
    let count = count as f32;
    let size = if compact { 19. } else { 12. };
    let icon = symbol_box("doc", size);
    let high: f32 = if compact { 36. } else { 24. };
    let gap = 3.;
    let wide = if back {
        (if compact { 80. } else { 54. }) + (icon + gap) * count
    } else {
        high.max(8. + (icon + gap) * count)
    };
    let y = if !back && count > 1. {
        y - high * 0.78
    } else {
        y
    };
    (Rect::new(x - wide / 2., y - high / 2., wide, high), size)
}

/// The handle in the middle of a link, which opens it. That of a loop shows its rounds.
fn link_mark(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    w: &Workflow,
    link: &Link,
    (x, y): (f32, f32),
    back: bool,
) {
    let name = |id| {
        let step = w.steps.iter().find(|s| s.id == id);
        step.map_or("", Step::title)
    };
    let (from, to) = (name(link.from), name(link.to));
    let open = s.flow.link.as_ref();
    let open = open.filter(|l| l.link.from == link.from && l.link.to == link.to);
    let mut more = String::new();
    let mut marks = Vec::new();
    if link.session {
        more.push_str(&format!(", {}", t!("same session")));
        marks.push("link")
    }
    if link.subagents > 0 {
        let most = t!("up to {n} subagents", n = link.subagents);
        more.push_str(&format!(", {most}"));
        marks.push("person.2")
    }
    if !link.instructions.trim().is_empty() {
        more.push_str(&format!(", {}", t!("with instructions")));
        marks.push("doc")
    }
    if back {
        marks.retain(|m| *m != "link")
    }
    let compact = s.flow.zoom < 0.7;
    let (rect, size) = mark_rect((x, y), compact, back, marks.len());
    let high = rect.h;
    let spot = ui.row().absolute().left(rect.x).top(rect.y);
    let spot = spot.size(rect.w, high).center().gap(3);
    let spot = spot
        .rounded(look.radius(high / 2.))
        .focus_within(|st| st.ring(2, look.color(ACCENT)));
    let label;
    let r = if back {
        let text = if link.rounds == 0 {
            "?".into()
        } else {
            link.rounds.to_string()
        };
        let rounds = if link.exact {
            t!("{n} rounds from {from} back to {to}", n = text, from, to)
        } else {
            t!(
                "At most {n} rounds from {from} back to {to}",
                n = text,
                from,
                to
            )
        };
        label = rounds + &more;
        let edge = if link.rounds == 0 { FAULT } else { ACCENT };
        spot.bg(look.color(PAPER))
            .border(1, look.color(edge))
            .hover(|s| s.bg(look.color(HOVER)))
            .children(|ui| {
                symbol(ui, look, "arrow.clockwise", size, edge);
                digits(ui, look, &text, size + 1., Face::Semibold, INK);
                for mark in marks {
                    symbol(ui, look, mark, size, SOFT)
                }
                action(ui, &label, open.is_some(), high)
            })
    } else {
        label = t!("Link from {from} to {to}", from, to) + &more;
        let spot = if marks.is_empty() {
            spot
        } else {
            spot.bg(look.color(PAPER)).border(1, look.color(LINE))
        };
        spot.hover(|s| s.bg(look.color(HOVER))).children(|ui| {
            if marks.is_empty() {
                dot(ui, look, FAINT, 7.)
            }
            for mark in marks {
                symbol(ui, look, mark, size, SOFT)
            }
            action(ui, &label, open.is_some(), high)
        })
    };
    hint_label(ui, look, &r, &label, "");
    on(s, r, || Msg::Flow(FlowMsg::Link(link.from, link.to)));
    if let Some(edit) = open {
        link_popup(ui, s, look, w, edit, r.rect())
    }
}

fn link_popup(ui: &mut Ui<'_>, s: &State, look: &Look, w: &Workflow, edit: &LinkEdit, at: Rect) {
    let (from, to) = (edit.link.from, edit.link.to);
    let agent = |id| w.steps.iter().find(|s| s.id == id).map(|s| s.agent);
    let alike = agent(from) == agent(to);
    menu_at(ui, s, look, at, 276., |ui| {
        let title = |id| w.steps.iter().find(|s| s.id == id).map_or("", Step::title);
        ui.row()
            .w_fill()
            .px(8)
            .gap(6)
            .h(MENU_H)
            .items_center()
            .children(|ui| {
                ui.row().max_w(96).children(|ui| {
                    caption(ui, look, title(from), 13., Face::Semibold, INK);
                });
                symbol(ui, look, "chevron.right", 10., SOFT);
                caption(ui, look, title(to), 13., Face::Semibold, INK).w_fill();
                let r = icon_button(ui, look, "trash", t!("Remove link"));
                on(s, r, || Msg::Flow(FlowMsg::RemoveLink(from, to)));
            });
        if edit.back {
            let invalid = !edit.rounds.is_empty() && edit.count().is_none();
            ui.row().w_fill().p(8).children(|ui| {
                ui.row()
                    .w_fill()
                    .rounded(look.radius(7.))
                    .when(invalid, |row| row.ring(2, look.color(FAULT)))
                    .children(|ui| {
                        let name = if edit.link.exact {
                            t!("Rounds of the loop")
                        } else {
                            t!("Most rounds of the loop")
                        };
                        let r = named_box(
                            ui,
                            look,
                            name,
                            t!("Rounds, 1 to 99"),
                            &edit.rounds,
                            1,
                            |text| s.send(Msg::Flow(FlowMsg::Rounds(text))),
                        );
                        claim(ui, s, &r, Focus::Menu("rounds"));
                        if r.lost_focus() {
                            s.send(Msg::Flow(FlowMsg::EndField))
                        }
                        if r.submitted() && !invalid {
                            s.send(Msg::Dismiss)
                        }
                    });
            });
            if invalid {
                ui.row().px(8).children(|ui| {
                    let text = t!("Use a number from 1 to 99");
                    caption(ui, look, text, 12., Face::Regular, FAULT);
                })
            }
            let early = !edit.link.exact;
            if switch_row(ui, look, t!("Can end early"), early).changed() {
                s.send(Msg::Flow(FlowMsg::Exact(early)))
            }
        }
        if from != to {
            if alike {
                let shared = edit.link.session;
                let r = switch_row(ui, look, t!("Same session"), shared);
                if !edit.back {
                    claim(ui, s, &r, Focus::Menu("rounds"))
                }
                if r.changed() {
                    s.send(Msg::Flow(FlowMsg::Share(!shared)))
                }
            } else {
                ui.row().w_fill().p(8).children(|ui| {
                    let text =
                        t!("Different agents cannot share a session. The result is passed on.");
                    ink(ui, look, text, 12., Face::Regular, SOFT, false).w_fill();
                })
            }
        }
        let allowed = edit.link.subagents > 0;
        let r = setting_row(ui, look, t!("Subagents"), |ui| {
            if allowed {
                ui.row().w(48).children(|ui| {
                    let hint = t!("1 to 99");
                    let most = &edit.subagents;
                    let r = named_box(ui, look, t!("Most subagents"), hint, most, 1, |text| {
                        s.send(Msg::Flow(FlowMsg::Subagents(text)))
                    });
                    if r.lost_focus() {
                        s.send(Msg::Flow(FlowMsg::EndField))
                    }
                });
            }
            ui.key("switch", |ui| on_off(ui, look, t!("Subagents"), allowed))
        });
        if !edit.back && !alike {
            claim(ui, s, &r, Focus::Menu("rounds"))
        }
        if r.changed() {
            s.send(Msg::Flow(FlowMsg::Allow(!allowed)))
        }
        if allowed && edit.most_subagents().is_none() {
            ui.row().px(8).children(|ui| {
                let text = t!("Use a number from 1 to 99");
                caption(ui, look, text, 12., Face::Regular, FAULT);
            })
        }
        ui.row().w_fill().p(8).children(|ui| {
            let step = w.steps.iter().find(|s| s.id == to);
            let hint = t!(
                "Instructions for {name}",
                name = step.map_or("", Step::title)
            );
            let text = &edit.link.instructions;
            let r = named_box(ui, look, t!("Link instructions"), &hint, text, 2, |text| {
                s.send(Msg::Flow(FlowMsg::Tell(text)))
            });
            if r.lost_focus() {
                s.send(Msg::Flow(FlowMsg::EndField))
            }
        });
    })
}

fn step_card(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    step: &Step,
    (x, y): (f32, f32),
    area: Rect,
    joined: bool,
) {
    let held = matches!(s.flow.held, Some(Held::Step { id, .. }) if id == step.id);
    let usable = s.stage.agents("").contains(&step.agent);
    let title = step.title();
    let compact = s.flow.zoom < 0.7;
    let selected = held
        || s.flow.step.as_ref().is_some_and(|edit| edit.id == step.id)
        || matches!(s.flow.held, Some(Held::Wire { from, .. }) if from == step.id);
    let edge = if selected { ACCENT } else { LINE };
    let card = ui.row().absolute().left(x).top(y).size(STEP_W, STEP_H);
    let r = card
        .px(14)
        .gap(10)
        .items_center()
        .rounded(look.radius(11.))
        .bg(look.color(PAPER))
        .border(if selected || compact { 2 } else { 1 }, look.color(edge))
        .shadow(
            6,
            1,
            look.color(INK).alpha(if look.dark { 0. } else { 0.08 }),
        )
        .hover(|s| s.border(2, look.color(if selected { ACCENT } else { FAINT })))
        .focus_within(|st| st.ring(2, look.color(ACCENT)))
        .children(|ui| {
            face(ui, s, look, step.agent, if compact { 30. } else { 20. });
            ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                if compact {
                    ink(ui, look, title, 22., Face::Semibold, INK, false)
                        .line_height(25)
                        .line_clamp(2)
                        .w_fill();
                    return;
                }
                caption(ui, look, title, 14., Face::Semibold, INK).w_fill();
                let mut parts = vec![model_name(s, step)];
                if !step.effort.is_empty() {
                    parts.push(effort_label(&step.effort))
                }
                let (text, tone) = if usable {
                    (parts.join(" · "), FAINT)
                } else {
                    (t!("Unavailable").into(), FAULT)
                };
                caption(ui, look, &text, 12., Face::Regular, tone).w_fill();
            });
            if !compact && step.chat {
                symbol(ui, look, "text.bubble", 12., FAINT)
            }
            if !compact && !step.skills.is_empty() {
                symbol(ui, look, "wand.and.stars", 12., FAINT)
            }
            if compact && !usable {
                symbol(ui, look, "exclamationmark.circle.fill", 18., FAULT);
            }
            action(ui, &t!("Edit {name}", name = title), selected, STEP_H)
        });
    if r.hovered() || r.focused() {
        let model = if usable {
            model_name(s, step)
        } else {
            t!("Unavailable")
        };
        let info = format!(
            "{title} · {} · {model} {}",
            step.agent.label(),
            effort_label(&step.effort)
        );
        hint_label(ui, look, &r, info.trim(), "");
    }
    let input = ui.input();
    let (pressed, released) = (input.pressed, input.released);
    let pointer = ui.pointer().map(|(x, y)| (x - area.x, y - area.y));
    if let Some((x, y)) = pointer
        && pressed
        && r.pressed()
        && !matches!(s.flow.held, Some(Held::Wire { .. }))
    {
        s.send(Msg::Flow(FlowMsg::Hold(Held::Step {
            id: step.id,
            x,
            y,
            dx: 0.,
            dy: 0.,
        })))
    } else if r.clicked() && !released {
        s.send(Msg::Flow(match s.flow.held {
            Some(Held::Wire { .. }) => FlowMsg::Join(step.id),
            _ => FlowMsg::Edit(step.id),
        }))
    }
    if r.focused() {
        for (key, dx, dy) in [
            (Key::Left, -1, 0),
            (Key::Right, 1, 0),
            (Key::Up, 0, -1),
            (Key::Down, 0, 1),
        ] {
            if ui.take_key(key) {
                s.send(Msg::Flow(FlowMsg::Nudge(step.id, dx, dy)))
            }
        }
    }
    let middle = y + STEP_H / 2.;
    let wired = matches!(s.flow.held, Some(Held::Wire { .. }));
    if wired || !joined {
        port(ui, look, x, middle, wired)
    }
    let hit = if compact { 36. } else { 24. };
    let label = t!("Connect {name}", name = title);
    let spot = ui
        .row()
        .absolute()
        .left(x + STEP_W - hit / 2.)
        .top(middle - hit / 2.);
    let r = spot
        .size(hit, hit)
        .children(|ui| action(ui, &label, false, hit));
    hint_label(ui, look, &r, &label, "");
    port(ui, look, x + STEP_W, middle, r.hovered() || r.focused());
    let hold = |(x, y)| {
        s.send(Msg::Flow(FlowMsg::Hold(Held::Wire {
            from: step.id,
            x,
            y,
            moved: false,
        })))
    };
    if let Some(at) = pointer
        && pressed
        && r.pressed()
    {
        hold(at)
    } else if r.clicked() && !released {
        let (left, top) = s.flow.pan;
        let zoom = s.flow.zoom;
        hold(((x + STEP_W + 40.) * zoom + left, middle * zoom + top))
    }
}

/// The small ring where links start and end.
fn port(ui: &mut Ui<'_>, look: &Look, x: f32, y: f32, on: bool) {
    let (paper, edge) = (
        look.color(PAPER),
        look.color(if on { ACCENT } else { FAINT }),
    );
    let spot = ui.row().absolute().left(x - 5.).top(y - 5.).size(10, 10);
    spot.children(|ui| {
        ui.canvas(10, 10).pointer_events_none().paint(|p| {
            p.rounded(Rect::new(0., 0., 10., 10.), 5., paper);
            p.circle((5., 5.), 4., 1.5, edge)
        });
    })
}

fn model_name<'a>(s: &'a State, step: &'a Step) -> &'a str {
    if step.model.is_empty() {
        return t!("Default model");
    }
    shown_model(s, step.agent, &step.model)
}

/// A value that opens a menu.
fn picker(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    menu: FlowMenu,
    (label, value): (&str, &str),
    agent: Option<Agent>,
) -> Option<Rect> {
    let open = s.flow.menu == Some(menu);
    let r = menu_item(ui, look, open, 8.)
        .w(Sizing::FILL)
        .h(30)
        .gap(6)
        .border(1, look.color(LINE))
        .children(|ui| {
            if let Some(agent) = agent {
                face(ui, s, look, agent, 16.);
            }
            menu_text(ui, look, value, INK, Face::Regular);
            symbol(ui, look, "chevron.down", 10., FAINT);
            action(ui, &format!("{label}, {value}"), open, 30.)
        });
    on(s, r, || Msg::Flow(FlowMsg::Menu(Some(menu))));
    open.then(|| r.rect())
}

/// A menu above the step popup. A click beside it leaves the popup open.
fn inner_menu(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    at: Rect,
    width: f32,
    body: impl FnOnce(&mut Ui<'_>),
) {
    let up = at.y > ui.window_size().1 / 2.;
    let edge = if up { at.y - 4. } else { at.bottom() + 4. };
    s.menus.borrow_mut().push(INNER_MENU);
    menu_layer(ui, INNER_MENU, |ui, closed| {
        if closed {
            s.send(Msg::Flow(FlowMsg::Menu(None)))
        }
        popup(ui, look, at.x, edge, width, up, body);
    })
}

fn choice_row(ui: &mut Ui<'_>, look: &Look, name: &str, chosen: bool) -> Response {
    menu_row(ui, look, false).children(|ui| {
        menu_text(ui, look, name, INK, Face::Regular);
        menu_check(ui, look, chosen);
        action(ui, name, chosen, MENU_H)
    })
}

pub(crate) fn effort_rows(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    levels: &[nimbeam_core::ModelItem],
    effort: &str,
    pick: impl Fn(&str) -> Msg,
) {
    let ids = levels
        .iter()
        .map(|l| (l.id.as_str(), effort_label(&l.name)));
    for (id, name) in std::iter::once(("", t!("Default"))).chain(ids) {
        let r = ui.key(id, |ui| choice_row(ui, look, name, effort == id));
        on(s, r, || pick(id))
    }
}

fn step_popup(ui: &mut Ui<'_>, s: &State, look: &Look, step: &Step) {
    let (w, h) = ui.window_size();
    let accounts = step_accounts(s, step);
    let width = if accounts.is_some() { 620f32 } else { 480. }.min(w - 24.);
    let change = |f: &dyn Fn(&mut Step)| {
        let mut next = step.clone();
        f(&mut next);
        Msg::Flow(FlowMsg::Change(next))
    };
    let kept = s
        .workflow()
        .and_then(|w| w.steps.iter().find(|s| s.id == step.id));
    let same = kept == Some(step);
    let starts = s.workflow().is_some_and(|w| {
        let mut links = w.links.iter().zip(w.loops());
        links.all(|(l, back)| back || l.to != step.id)
    });
    if s.flow.menu.is_none() && ui.take_key(Key::Escape)
        || veil(ui, look, t!("Close dialog")).clicked() && same
    {
        s.send(Msg::Dismiss)
    }
    let top = ((h - if starts { 380. } else { 330. }) / 2.).max(MENU_TOP);
    popup(ui, look, (w - width) / 2., top, width, false, |ui| {
        ui.column().w_fill().p(12).gap(10).children(|ui| {
            let r = text_box(ui, look, t!("Name"), &step.name, 1, |name| {
                s.send(change(&|step| step.name.clone_from(&name)))
            });
            claim(ui, s, &r, Focus::Menu("step"));
            if r.submitted() {
                s.send(Msg::Flow(FlowMsg::SaveStep))
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let name = step.agent.label();
                let menu = FlowMenu::Agent;
                if let Some(at) = picker(ui, s, look, menu, (t!("Agent"), name), Some(step.agent)) {
                    agent_menu(ui, s, look, step, at)
                }
                if let Some(accounts) = accounts {
                    account_picker(ui, s, look, step, accounts)
                }
                let name = model_name(s, step);
                if let Some(at) = picker(ui, s, look, FlowMenu::Model, (t!("Model"), name), None) {
                    model_menu(ui, s, look, step, at)
                }
                let levels = models_of(s, step.agent).levels(&step.model);
                let effort = !levels.is_empty() || !step.effort.is_empty();
                let name = if step.effort.is_empty() {
                    t!("Default effort")
                } else {
                    effort_label(&step.effort)
                };
                let menu = FlowMenu::Effort;
                if effort && let Some(at) = picker(ui, s, look, menu, (t!("Effort"), name), None) {
                    inner_menu(ui, s, look, at, 160., |ui| {
                        effort_rows(ui, s, look, &levels, &step.effort, |id| {
                            change(&|step| step.effort = id.into())
                        })
                    })
                }
                let open = s.flow.menu == Some(FlowMenu::Ranks);
                let r = toggle(ui, look, "medal", t!("Compare models"), open, SOFT);
                on(s, r, || Msg::Flow(FlowMsg::Menu(Some(FlowMenu::Ranks))));
                if open {
                    let at = right_aligned(r.rect(), RANKS_W);
                    inner_menu(ui, s, look, at, RANKS_W, |ui| {
                        let now = Choice {
                            agent: step.agent,
                            model: step.model.clone(),
                            effort: step.effort.clone(),
                        };
                        ranked(ui, s, look, Some(&now), |choice| {
                            let Choice {
                                agent,
                                model,
                                effort,
                            } = choice;
                            Msg::Flow(FlowMsg::Change(Step {
                                agent,
                                model,
                                effort,
                                ..step.clone()
                            }))
                        })
                    })
                }
            });
            skills(ui, s, look, step);
            let hint = t!("What this step should do");
            named_box(
                ui,
                look,
                t!("Instructions"),
                hint,
                &step.instructions,
                if h < 540. { 4 } else { 6 },
                |text| s.send(change(&|step| step.instructions.clone_from(&text))),
            );
            if starts {
                let r = switch_row(ui, look, t!("Continue the chat session"), step.chat);
                if r.changed() {
                    s.send(change(&|step| step.chat = !step.chat))
                }
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let r = icon_button(ui, look, "trash", t!("Remove step"));
                on(s, r, || Msg::Flow(FlowMsg::RemoveStep));
                ui.spacer();
                let r = chip(ui, look, t!("Cancel"), |_| {});
                on(s, r, || Msg::Dismiss);
                let r = main_button(ui, look, t!("Save"), INK);
                on(s, r, || Msg::Flow(FlowMsg::SaveStep))
            })
        })
    });
}

fn agent_menu(ui: &mut Ui<'_>, s: &State, look: &Look, step: &Step, at: Rect) {
    inner_menu(ui, s, look, at, 200., |ui| {
        for m in s.stage.available.iter().filter(|m| m.account == 0) {
            let name = m.agent.label();
            let r = ui.key(member_key(*m), |ui| {
                menu_row(ui, look, false).children(|ui| {
                    face(ui, s, look, m.agent, 18.);
                    menu_text(ui, look, name, INK, Face::Regular);
                    menu_check(ui, look, m.agent == step.agent);
                    action(ui, name, m.agent == step.agent, MENU_H)
                })
            });
            on(s, r, || {
                let mut next = step.clone();
                if next.agent != m.agent {
                    next.agent = m.agent;
                    next.model.clear();
                    next.effort.clear()
                }
                Msg::Flow(FlowMsg::Change(next))
            })
        }
    })
}

/// The accounts a step can choose from, and the name of the chosen one.
/// Nothing when the agent has a single account and the chosen one is not gone.
fn step_accounts<'a>(s: &'a State, step: &Step) -> Option<(Vec<Member>, &'a str)> {
    let agent = step.agent;
    let members = s.stage.available.iter().copied();
    let members: Vec<_> = members.filter(|m| m.agent == agent).collect();
    let chosen = step.account.map(|account| Member { agent, account });
    let gone = chosen.is_some_and(|m| !s.settings.members(agent).contains(&m));
    let name = match chosen {
        None => t!("Default account"),
        Some(_) if gone => t!("Removed account"),
        Some(m) => s.settings.label(m),
    };
    (members.len() > 1 || gone).then_some((members, name))
}

fn account_picker(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    step: &Step,
    (members, name): (Vec<Member>, &str),
) {
    let Some(at) = picker(ui, s, look, FlowMenu::Account, (t!("Account"), name), None) else {
        return;
    };
    let choose = |account| {
        Msg::Flow(FlowMsg::Change(Step {
            account,
            ..step.clone()
        }))
    };
    inner_menu(ui, s, look, at, 200., |ui| {
        let r = choice_row(ui, look, t!("Default"), step.account.is_none());
        on(s, r, || choose(None));
        for m in members {
            let name = s.settings.label(m);
            let r = ui.key(member_key(m), |ui| {
                choice_row(ui, look, name, step.account == Some(m.account))
            });
            on(s, r, || choose(Some(m.account)))
        }
    })
}

fn model_menu(ui: &mut Ui<'_>, s: &State, look: &Look, step: &Step, at: Rect) {
    let list = models_of(s, step.agent);
    let choose = |id: &str| {
        let mut next = step.clone();
        next.model = id.trim().into();
        if !list.levels(&next.model).iter().any(|l| l.id == next.effort) {
            next.effort.clear()
        }
        Msg::Flow(FlowMsg::Change(next))
    };
    inner_menu(ui, s, look, at, 240., |ui| {
        let r = choice_row(ui, look, t!("Default"), step.model.is_empty());
        on(s, r, || choose(""));
        let rows = list.names.len().min(8);
        if rows > 0 {
            ui.scroll().w_fill().h(rows as f32 * MENU_H).children(|ui| {
                for m in &list.names {
                    let name = model_label(step.agent, &m.name);
                    let r = ui.key(&m.id, |ui| choice_row(ui, look, name, step.model == m.id));
                    on(s, r, || choose(&m.id))
                }
            })
        } else if s.models.searching || s.models.wanted.is_some() {
            pulse(ui, look, FAINT, 16.)
        }
        ui.row()
            .w_fill()
            .h(MENU_H)
            .pl(8)
            .items_center()
            .children(|ui| {
                let r = field(ui, look, t!("Other model"), &s.flow.typed, |text| {
                    s.send(Msg::Flow(FlowMsg::Typed(text)))
                });
                if r.submitted() {
                    s.send(choose(&s.flow.typed))
                }
            })
    })
}

pub const BAR_W: f32 = 72.;

/// A level from 0 to 1. The place of an unknown one stays empty.
pub fn level_bar(
    ui: &mut Ui<'_>,
    look: &Look,
    level: Option<f32>,
    tone: Tone,
    width: f32,
) -> Response {
    let (empty, full) = (look.color(LINE), look.color(tone));
    ui.canvas(width, 4).paint(|p| {
        let Some(level) = level else { return };
        p.rounded(Rect::new(0., 0., width, 4.), 2., empty);
        let w = (width * level).max(4.);
        p.rounded(Rect::new(0., 0., w, 4.), 2., full)
    })
}

pub const RANKS_W: f32 = 520.;

/// The models of the user, sorted by one aspect. `now` is the chosen one, a click picks another.
pub fn ranked(
    ui: &mut Ui<'_>,
    s: &State,
    look: &Look,
    now: Option<&Choice>,
    pick: impl Fn(Choice) -> Msg,
) {
    const COST: f32 = 52.;
    let ranks = &s.ranks;
    let searching = s.models.searching || s.models.wanted.is_some();
    let list_h = Aspect::ALL.len() as f32 * MENU_H;
    ui.row().w_fill().h(list_h).gap(8).children(|ui| {
        ui.column().w(124).children(|ui| {
            for aspect in Aspect::ALL {
                let (name, chosen) = (tr(aspect.label()), aspect == ranks.aspect);
                let r = ui.key(aspect.label(), |ui| {
                    menu_row(ui, look, chosen).children(|ui| {
                        menu_text(
                            ui,
                            look,
                            name,
                            INK,
                            if chosen {
                                Face::Semibold
                            } else {
                                Face::Regular
                            },
                        );
                        action(ui, name, chosen, MENU_H)
                    })
                });
                on(s, r, || Msg::Flow(FlowMsg::Rank(aspect)))
            }
        });
        ui.row().w(1).h_fill().bg(look.color(LINE)).children(|_| {});
        ui.column().w(Sizing::FILL).children(|ui| {
            if ranks.found.is_empty() {
                if searching {
                    return pulse(ui, look, FAINT, 16.);
                }
                let agents = s.stage.agents("").into_iter();
                let names: Vec<_> = agents.map(|agent| agent.label()).collect();
                let note = if names.is_empty() {
                    t!("No agent is ready.").into()
                } else {
                    t!("No scores for {names}.", names = names.join(", "))
                };
                meter_note(ui, look, &note);
                let r = add_item(ui, look, t!("Add"));
                on(s, r, || Msg::Settings(true));
                return;
            }
            let cost = |m: &RankedModel| m.cost.map(|c| format!("${c:.2}"));
            meter_row(ui, 24.).children(|ui| {
                caption(ui, look, t!("Model"), 12., Face::Medium, SOFT).w_fill();
                let name = if ranks.aspect == Aspect::Cost {
                    tr(Aspect::Coding.label())
                } else {
                    t!("Score")
                };
                ui.row().w(BAR_W).justify_end().children(|ui| {
                    caption(ui, look, name, 12., Face::Regular, FAINT);
                });
                ui.row().w(COST).justify_end().children(|ui| {
                    caption(ui, look, t!("Per task"), 12., Face::Regular, FAINT);
                });
            });
            ui.key(ranks.aspect, |ui| {
                ui.scroll().w_fill().h(list_h - 24.).children(|ui| {
                    for m in &ranks.found {
                        let chosen = now == Some(&m.choice());
                        let label = [m.name.as_str(), effort_label(&m.effort)].join(" ");
                        let label = format!("{}, {}", label.trim(), m.agent.label());
                        let score = m.score.map(|n| t!("Score {n}", n = format!("{n:.0}")));
                        let score = score.unwrap_or_default();
                        let spoken = [label.as_str(), &score].join(", ");
                        let r = ui.key(&label, |ui| {
                            menu_row(ui, look, chosen).children(|ui| {
                                face(ui, s, look, m.agent, 18.);
                                ui.row()
                                    .w(Sizing::FILL)
                                    .min_w(0)
                                    .gap(6)
                                    .items_center()
                                    .children(|ui| {
                                        caption(
                                            ui,
                                            look,
                                            &m.name,
                                            13.,
                                            if chosen {
                                                Face::Semibold
                                            } else {
                                                Face::Regular
                                            },
                                            INK,
                                        )
                                        .w_fill();
                                        let effort = effort_label(&m.effort);
                                        caption(ui, look, effort, 12., Face::Regular, FAINT);
                                    });
                                ui.row().w(BAR_W).items_center().gap(6).children(|ui| {
                                    level_bar(ui, look, m.score.map(|_| m.share), ACCENT, 32.);
                                    let value =
                                        m.score.map(|n| format!("{n:.0}")).unwrap_or_default();
                                    digits(ui, look, &value, 12., Face::Regular, SOFT).w_fill();
                                });
                                ui.row().w(COST).justify_end().children(|ui| {
                                    let cost = cost(m).unwrap_or_default();
                                    digits(ui, look, &cost, 12., Face::Regular, SOFT);
                                });
                                action(ui, &spoken, chosen, MENU_H)
                            })
                        });
                        if !score.is_empty() {
                            hint_label(ui, look, &r, &score, "");
                        }
                        on(s, r, || pick(m.choice()))
                    }
                })
            })
        })
    });
    menu_rule(ui, look);
    meter_row(ui, 26.).pr(0).children(|ui| {
        let board = ranks.data.board(ranks.aspect);
        let date = board.map_or("", |b| &b.date);
        let text = ["Arena", date, "CC BY 4.0"].join("  ");
        digits(ui, look, &text, 12., Face::Regular, FAINT);
        ui.spacer();
        if let Some(level) = ranks.loading {
            let level = ui.animate("loading", level);
            let r = level_bar(ui, look, Some(level), FAINT, BAR_W);
            hint_label(ui, look, &r, t!("Loading new rankings"), "");
        } else if searching {
            pulse(ui, look, FAINT, 12.)
        }
        let r = icon_button(ui, look, "arrow.up.right", t!("Open the data of Arena"));
        on(s, r, || Msg::Meter(MeterMsg::Page(RANKINGS_URL)))
    });
}

fn skills(ui: &mut Ui<'_>, s: &State, look: &Look, step: &Step) {
    ui.flow().w_fill().gap(6).children(|ui| {
        for name in &step.skills {
            ui.key(name, |ui| {
                let r = menu_item(ui, look, true, 8.)
                    .w(Sizing::Fit)
                    .max_w(240)
                    .h(26)
                    .gap(6)
                    .children(|ui| {
                        caption(ui, look, name, 12., Face::Medium, INK);
                        symbol(ui, look, "xmark", 8., FAINT);
                        action(ui, &t!("Remove skill {name}", name), false, 26.)
                    });
                on(s, r, || Msg::Flow(FlowMsg::Skill(name.clone())))
            })
        }
        let r = chip(ui, look, t!("Skills"), |ui| {
            symbol(ui, look, "plus", 11., SOFT)
        });
        on(s, r, || Msg::Flow(FlowMsg::Menu(Some(FlowMenu::Skills))));
        if s.flow.menu != Some(FlowMenu::Skills) {
            return;
        }
        let typed = s.flow.typed.trim().to_lowercase();
        inner_menu(ui, s, look, r.rect(), 280., |ui| {
            ui.row()
                .w_fill()
                .h(MENU_H)
                .px(8)
                .items_center()
                .children(|ui| {
                    let r = field(ui, look, t!("Name of a skill"), &s.flow.typed, |text| {
                        s.send(Msg::Flow(FlowMsg::Typed(text)))
                    });
                    claim(ui, s, &r, Focus::Menu("flow"));
                    if r.submitted() {
                        s.send(Msg::Flow(FlowMsg::Skill(s.flow.typed.clone())))
                    }
                });
            let found: Vec<_> = s
                .flow
                .skills
                .iter()
                .filter(|name| name.to_lowercase().contains(&typed))
                .collect();
            let rows = found.len().min(8) as f32 * MENU_H;
            if found.is_empty() {
                return;
            }
            ui.scroll().w_fill().h(rows).children(|ui| {
                for name in found {
                    let chosen = step.skills.contains(name);
                    let r = ui.key(name, |ui| choice_row(ui, look, name, chosen));
                    on(s, r, || Msg::Flow(FlowMsg::Skill(name.clone())))
                }
            })
        })
    });
    if step.skills.is_empty() && step.instructions.is_empty() && s.flow.menu.is_none() {
        let note = t!("The step also gets the prompt and the results of the steps before it.");
        ink(ui, look, note, 12., Face::Regular, SOFT, false).w_fill();
    }
}
