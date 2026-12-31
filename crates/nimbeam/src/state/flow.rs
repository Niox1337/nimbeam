use super::*;
use nimbeam_core::{Aspect, Link, MOST_ROUNDS, MOST_SUBAGENTS, Step, Workflow, skill_names};
use nimbeam_locale::t;

pub const STEP_W: f32 = 196.;
pub const STEP_H: f32 = 60.;
pub(crate) const GRID: f32 = 8.;

pub enum FlowMsg {
    /// Opens the workflow at this place.
    Show(usize),
    Add,
    Menu(Option<FlowMenu>),
    Name(String),
    SaveName,
    Remove,
    /// Shows all steps.
    Fit,
    /// The canvas has this size.
    Size(f32, f32),
    Pan(f32, f32),
    Zoom(f32, f32, f32),
    Hold(Held),
    /// Moves what is held to this point of the canvas.
    Move(f32, f32),
    Release,
    Drop,
    /// Joins the step whose wire is held to this one.
    Join(u64),
    Nudge(u64, i64, i64),
    Undo,
    Redo,
    AddStep,
    /// Adds a step with this agent, model and effort.
    AddRanked(Choice),
    Edit(u64),
    Change(Step),
    /// Sorts the ranked models by this aspect.
    Rank(Aspect),
    Skill(String),
    Typed(String),
    SaveStep,
    RemoveStep,
    /// Opens the number of rounds of a link.
    Link(u64, u64),
    Rounds(String),
    /// Whether the loop runs all its rounds.
    Exact(bool),
    /// Whether the open link hands on the session.
    Share(bool),
    /// What the open link tells the step after it.
    Tell(String),
    /// Whether the step after the open link may use subagents.
    Allow(bool),
    /// The most subagents of that step.
    Subagents(String),
    EndField,
    RemoveLink(u64, u64),
    /// Opens the workflows in the prompt box.
    Choose,
    /// Runs the next prompt with this workflow, or with none.
    Use(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FlowMenu {
    List,
    Name,
    Agent,
    Account,
    Model,
    Effort,
    /// The ranked models.
    Ranks,
    Skills,
    /// The workflows in the prompt box.
    Prompt,
}

/// What the pointer holds on the canvas. Points count from the top left of the canvas.
#[derive(Clone, Copy, PartialEq)]
pub enum Held {
    Canvas {
        x: f32,
        y: f32,
    },
    Step {
        id: u64,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    Wire {
        from: u64,
        x: f32,
        y: f32,
        moved: bool,
    },
}

/// The open link. Only one that closes a loop has rounds.
pub struct LinkEdit {
    pub link: Link,
    pub back: bool,
    replaced: bool,
    pub rounds: String,
    pub subagents: String,
}

#[derive(Default)]
struct FlowHistory {
    undo: VecDeque<Workflow>,
    redo: Vec<Workflow>,
}

#[derive(Clone, Copy, PartialEq)]
enum LinkField {
    Rounds,
    Subagents,
    Instructions,
}

pub struct FlowState {
    history: HashMap<String, FlowHistory>,
    typing: Option<LinkField>,
    pub at: usize,
    pub pan: (f32, f32),
    pub zoom: f32,
    pub fitted: bool,
    pub held: Option<Held>,
    pub menu: Option<FlowMenu>,
    pub step: Option<Step>,
    pub link: Option<LinkEdit>,
    /// The text of the open field.
    pub typed: String,
    pub skills: Vec<String>,
    /// The workflow that an open confirmation is about.
    pub doomed: Option<Workflow>,
    /// The size of the canvas.
    pub size: (f32, f32),
}

impl Default for FlowState {
    fn default() -> Self {
        Self {
            history: HashMap::new(),
            typing: None,
            at: 0,
            pan: (0., 0.),
            zoom: 1.,
            fitted: false,
            held: None,
            menu: None,
            step: None,
            link: None,
            typed: String::new(),
            skills: Vec::new(),
            doomed: None,
            size: (0., 0.),
        }
    }
}

impl FlowState {
    pub fn can_undo(&self, w: &Workflow) -> bool {
        self.history
            .get(&w.name)
            .is_some_and(|h| !h.undo.is_empty())
    }

    pub fn select(&mut self, at: usize) {
        *self = Self {
            at,
            history: take(&mut self.history),
            ..Default::default()
        }
    }

    pub fn retain_history(&mut self, old: &[Workflow], new: &[Workflow]) {
        if old.get(self.at).is_some_and(|w| !new.contains(w)) {
            self.typing = None
        }
        self.history.retain(|name, _| {
            old.iter()
                .find(|w| w.name == *name)
                .is_some_and(|w| new.contains(w))
        })
    }

    /// Closes every menu and popup.
    pub fn dismiss(&mut self) {
        self.held = None;
        self.menu = None;
        self.step = None;
        self.link = None;
        self.typing = None;
        self.typed.clear()
    }

    /// Where a point of the canvas is among the steps.
    pub fn inside(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.pan.0) / self.zoom, (y - self.pan.1) / self.zoom)
    }

    /// Where a step is, also while it is dragged.
    pub fn place(&self, step: &Step) -> (f32, f32) {
        match self.held {
            Some(Held::Step { id, dx, dy, .. }) if id == step.id => {
                (step.x as f32 + dx, step.y as f32 + dy)
            }
            _ => (step.x as f32, step.y as f32),
        }
    }

    fn fit(&mut self, steps: &[Step]) {
        let (w, h) = self.size;
        self.fitted = true;
        self.zoom = 1.;
        let xs = steps.iter().map(|s| s.x as f32);
        let ys = steps.iter().map(|s| s.y as f32);
        let (left, right) = (
            xs.clone().fold(f32::MAX, f32::min),
            xs.fold(f32::MIN, f32::max),
        );
        let (top, bottom) = (
            ys.clone().fold(f32::MAX, f32::min),
            ys.fold(f32::MIN, f32::max),
        );
        if steps.is_empty() {
            self.pan = (0., 0.);
            return;
        }
        let (wide, high) = (right - left + STEP_W, bottom - top + STEP_H);
        self.zoom = ((w - 64.) / wide).min((h - 64.) / high).clamp(0.25, 1.);
        self.pan = (
            ((w - wide * self.zoom) / 2. - left * self.zoom).round(),
            ((h - high * self.zoom) / 2. - top * self.zoom).round(),
        )
    }
}

impl LinkEdit {
    /// The number of rounds, when it is one.
    pub fn count(&self) -> Option<u64> {
        let count = self.rounds.trim().parse().ok()?;
        (1..=MOST_ROUNDS).contains(&count).then_some(count)
    }

    /// The most subagents, when it is a number.
    pub fn most_subagents(&self) -> Option<u64> {
        let most = self.subagents.trim().parse().ok()?;
        (1..=MOST_SUBAGENTS).contains(&most).then_some(most)
    }
}

fn snap(x: f32) -> i64 {
    ((x / GRID).round() * GRID) as i64
}

/// A name no other workflow has.
fn free_name(list: &[Workflow], at: Option<usize>, wanted: &str) -> String {
    let wanted = match wanted.trim() {
        "" => t!("Workflow"),
        name => name,
    };
    let taken = |name: &str| {
        let mut others = list.iter().enumerate().filter(|(i, _)| Some(*i) != at);
        others.any(|(_, w)| w.name.eq_ignore_ascii_case(name))
    };
    let mut names = (2..).map(|n| format!("{wanted} {n}"));
    if !taken(wanted) {
        return wanted.into();
    }
    names.find(|name| !taken(name)).unwrap_or_default()
}

impl State {
    pub fn workflow(&self) -> Option<&Workflow> {
        self.settings.workflows.get(self.flow.at)
    }
}

/// Removes a workflow if it is still there as it was.
pub fn remove_workflow(s: &mut State, w: &Workflow) {
    let list = &mut s.settings.workflows;
    let Some(at) = list.iter().position(|other| other == w) else {
        return;
    };
    list.remove(at);
    if w.name == s.setup.workflow {
        s.setup.workflow.clear()
    }
    s.flow.history.remove(&w.name);
    s.flow.select(0);
    save_flow(s)
}

/// Gives the prompts that wait for a workflow its new name.
fn rename_choices(s: &mut State, old: &str, name: &str) {
    let rename = |chosen: &mut String| {
        let found = chosen == old;
        if found {
            name.clone_into(chosen)
        }
        found
    };
    for t in &mut s.stage.threads {
        let cues = t.cues.iter_mut().map(|c| &mut c.setup);
        let mut found = false;
        for setup in cues.chain(t.queue.iter_mut().map(|q| &mut q.setup)) {
            found |= rename(&mut setup.workflow)
        }
        if found {
            s.stage.saves.push(t.id)
        }
    }
    let drafts = &mut s.composer.drafts;
    drafts.dirty |= rename(&mut s.setup.workflow);
    for setup in drafts.saved.iter_mut().filter_map(|d| d.setup.as_mut()) {
        drafts.dirty |= rename(&mut setup.workflow)
    }
    for chosen in s.phones.workflows.values_mut() {
        rename(chosen);
    }
    if let Some(first) = &mut s.git.first {
        rename(&mut first.setup.workflow);
        if let Some(c) = &mut first.cue {
            rename(&mut c.setup.workflow);
        }
    }
}

fn save_flow(s: &mut State) {
    s.save_settings = true;
    s.brief()
}

fn restore_flow(s: &mut State, redo: bool) {
    let Some(w) = s.settings.workflows.get_mut(s.flow.at) else {
        return;
    };
    let Some(h) = s.flow.history.get_mut(&w.name) else {
        return;
    };
    if redo {
        let Some(next) = h.redo.pop() else { return };
        h.undo.push_back(std::mem::replace(w, next))
    } else {
        let Some(previous) = h.undo.pop_back() else {
            return;
        };
        h.redo.push(std::mem::replace(w, previous))
    }
    s.flow.dismiss();
    save_flow(s)
}

/// Consecutive changes in one text field share a snapshot.
fn change(s: &mut State, field: Option<LinkField>, f: impl FnOnce(&mut Workflow)) {
    let Some(w) = s.settings.workflows.get_mut(s.flow.at) else {
        return;
    };
    let continuing = field.is_some() && field == s.flow.typing;
    let before = (!continuing).then(|| w.clone());
    f(w);
    w.tidy();
    if before.as_ref() == Some(w) {
        return;
    }
    let h = s.flow.history.entry(w.name.clone()).or_default();
    h.redo.clear();
    s.flow.typing = field;
    if let Some(before) = before {
        if h.undo.len() == 64 {
            h.undo.pop_front();
        }
        h.undo.push_back(before)
    } else if h.undo.back() == Some(w) {
        h.undo.pop_back();
        s.flow.typing = None
    }
    save_flow(s)
}

fn new_step(s: &State, x: f32, y: f32) -> Option<Step> {
    let lead = s.setup.lead();
    let agent = if s.stage.available.contains(&lead) {
        lead.agent
    } else {
        s.stage.available.first().map_or(lead.agent, |m| m.agent)
    };
    let w = s.workflow()?;
    let id = w
        .steps
        .iter()
        .map(|s| s.id)
        .max()
        .unwrap_or_default()
        .checked_add(1)?;
    let (x, y) = crate::view::settings::free_place(w, snap(x), snap(y), &s.flow);
    Some(Step {
        id,
        agent,
        name: t!("Step {id}", id),
        x,
        y,
        ..Default::default()
    })
}

/// Joins two steps. A link that closes a loop first asks for the number of rounds.
fn join(s: &mut State, from: u64, to: u64) {
    let Some(w) = s.workflow() else { return };
    if w.links.iter().any(|l| l.from == from && l.to == to) {
        return;
    }
    if w.closes(from, to) {
        s.flow.link = Some(LinkEdit {
            link: Link {
                from,
                to,
                ..Default::default()
            },
            back: true,
            replaced: false,
            subagents: String::new(),
            rounds: String::new(),
        });
        s.focus(Focus::Menu("rounds"));
        return;
    }
    change(s, None, |w| {
        w.links.push(Link {
            from,
            to,
            ..Default::default()
        })
    })
}

/// Stores the open link, unless it closes a loop and still has no rounds.
fn store_link(s: &mut State, field: Option<LinkField>) {
    let Some(edit) = &s.flow.link else { return };
    let (link, back) = (edit.link.clone(), edit.back);
    if back && link.rounds == 0 {
        return;
    }
    let mut replaced = false;
    change(s, field, |w| {
        let loops = w.loops();
        let mut loops = loops.iter();
        w.links.retain_mut(|l| {
            let other = loops.next() == Some(&true);
            let same = l.from == link.from && l.to == link.to;
            if !back && !other && (l.from == link.from || l.to == link.to) {
                l.session &= !link.session
            }
            // A step has one way back.
            let replace = !same && back && other && l.from == link.from;
            replaced |= replace;
            !replace
        });
        let same = |l: &&mut Link| l.from == link.from && l.to == link.to;
        match w.links.iter_mut().find(same) {
            Some(l) => *l = link,
            None => w.links.push(link),
        }
    });
    if let Some(edit) = &mut s.flow.link {
        edit.replaced |= replaced;
        if edit.replaced {
            s.notice = t!("Previous return link replaced.").into()
        }
    }
}

fn release(s: &mut State) {
    match s.flow.held.take() {
        Some(Held::Step { id, dx, dy, .. }) if dx.hypot(dy) >= 3. => change(s, None, |w| {
            if let Some(step) = w.steps.iter_mut().find(|s| s.id == id) {
                step.x = snap(step.x as f32 + dx);
                step.y = snap(step.y as f32 + dy)
            }
        }),
        Some(Held::Step { id, .. }) => update_flow(s, FlowMsg::Edit(id)),
        // A click on the end of a step keeps the wire until the next click.
        Some(held @ Held::Wire { moved: false, .. }) => s.flow.held = Some(held),
        Some(Held::Wire { from, x, y, .. }) => {
            let (x, y) = s.flow.inside(x, y);
            let hit = |step: &&Step| {
                let (left, top) = (step.x as f32, step.y as f32);
                (left - 14. ..left + STEP_W).contains(&x) && (top..top + STEP_H).contains(&y)
            };
            let target = s.workflow().and_then(|w| w.steps.iter().rfind(hit));
            if let Some(step) = target {
                join(s, from, step.id)
            } else if let Some(step) = new_step(s, x, y - STEP_H / 2.) {
                change(s, None, |w| {
                    w.links.push(Link {
                        from,
                        to: step.id,
                        ..Default::default()
                    });
                    w.steps.push(step)
                })
            }
        }
        _ => {}
    }
}

pub fn update_flow(s: &mut State, msg: FlowMsg) {
    match msg {
        FlowMsg::Show(at) => {
            s.flow.select(at);
            if !s.in_settings || s.page.section != Section::Workflows {
                s.show_section(Section::Workflows)
            }
        }
        FlowMsg::Add => {
            let list = &mut s.settings.workflows;
            let name = free_name(list, None, "");
            list.push(Workflow {
                name,
                ..Default::default()
            });
            let at = list.len() - 1;
            update_flow(s, FlowMsg::Show(at));
            if let Some(step) = new_step(s, 0., 0.) {
                s.settings.workflows[at].steps.push(step);
                save_flow(s)
            }
        }
        FlowMsg::Menu(menu) => {
            s.flow.typed = match (menu, &s.flow.step) {
                (Some(FlowMenu::Name), _) => s.workflow().map_or(String::new(), |w| w.name.clone()),
                (Some(FlowMenu::Model), Some(step))
                    if known_model(s, step.agent, &step.model).is_none() =>
                {
                    step.model.clone()
                }
                _ => String::new(),
            };
            if menu == Some(FlowMenu::Skills) {
                s.flow.skills = skill_names(&s.setup.folder)
            }
            let agent = s.flow.step.as_ref().map(|step| step.agent);
            if menu == Some(FlowMenu::Model)
                && let Some(agent @ (Agent::Codex | Agent::Antigravity)) = agent
                && !s.models.listed.iter().any(|l| l.agent == agent)
            {
                s.models.wanted = Some(agent)
            }
            s.flow.menu = menu;
            if menu == Some(FlowMenu::Ranks) {
                open_ranks(s)
            }
            if matches!(menu, Some(FlowMenu::Name | FlowMenu::Skills)) {
                s.focus(Focus::Menu("flow"))
            }
        }
        FlowMsg::Name(text) | FlowMsg::Typed(text) => s.flow.typed = text,
        FlowMsg::SaveName => {
            let at = s.flow.at;
            let name = free_name(&s.settings.workflows, Some(at), &s.flow.typed);
            if let Some(old) = s.workflow().map(|w| w.name.clone())
                && !old.is_empty()
                && old != name
            {
                rename_choices(s, &old, &name);
            }
            if let Some(w) = s.settings.workflows.get_mut(at) {
                if let Some(mut h) = s.flow.history.remove(&w.name) {
                    for snapshot in h.undo.iter_mut().chain(&mut h.redo) {
                        snapshot.name.clone_from(&name)
                    }
                    s.flow.history.insert(name.clone(), h);
                }
                w.name = name;
                save_flow(s)
            }
            s.flow.dismiss()
        }
        FlowMsg::Remove => {
            if let Some(w) = s.workflow().cloned() {
                remove_workflow(s, &w)
            }
        }
        FlowMsg::Fit => {
            let list = &s.settings.workflows;
            let steps = list.get(s.flow.at).map_or(&[][..], |w| &w.steps);
            s.flow.fit(steps)
        }
        FlowMsg::Size(w, h) => {
            s.flow.size = (w, h);
            if !s.flow.fitted {
                update_flow(s, FlowMsg::Fit)
            }
        }
        FlowMsg::Pan(x, y) => {
            s.flow.pan.0 += x;
            s.flow.pan.1 += y
        }
        FlowMsg::Zoom(factor, x, y) => {
            let zoom = (s.flow.zoom * factor).clamp(0.25, 2.);
            let (left, top) = s.flow.inside(x, y);
            s.flow.zoom = zoom;
            s.flow.pan = (x - left * zoom, y - top * zoom)
        }
        FlowMsg::Hold(held) => {
            s.flow.dismiss();
            s.flow.held = Some(held)
        }
        FlowMsg::Move(x, y) => {
            let zoom = s.flow.zoom;
            match &mut s.flow.held {
                Some(Held::Canvas { x: from, y: down }) => {
                    s.flow.pan.0 += x - *from;
                    s.flow.pan.1 += y - *down;
                    (*from, *down) = (x, y)
                }
                Some(Held::Step {
                    x: from,
                    y: down,
                    dx,
                    dy,
                    ..
                }) => (*dx, *dy) = ((x - *from) / zoom, (y - *down) / zoom),
                Some(Held::Wire {
                    x: from,
                    y: down,
                    moved,
                    ..
                }) => {
                    *moved |= (x - *from).hypot(y - *down) >= 3.;
                    (*from, *down) = (x, y)
                }
                None => {}
            }
        }
        FlowMsg::Release => release(s),
        FlowMsg::Drop => s.flow.held = None,
        FlowMsg::Join(to) => {
            if let Some(Held::Wire { from, .. }) = s.flow.held.take() {
                join(s, from, to)
            }
        }
        FlowMsg::Nudge(id, x, y) => change(s, None, |w| {
            if let Some(step) = w.steps.iter_mut().find(|s| s.id == id) {
                step.x += x * GRID as i64;
                step.y += y * GRID as i64
            }
        }),
        FlowMsg::Undo => restore_flow(s, false),
        FlowMsg::Redo => restore_flow(s, true),
        FlowMsg::AddStep => {
            let (x, y) = s.flow.inside(s.flow.size.0 / 2., s.flow.size.1 / 2.);
            if let Some(step) = new_step(s, x - STEP_W / 2., y - STEP_H / 2.) {
                change(s, None, |w| w.steps.push(step))
            }
        }
        FlowMsg::AddRanked(choice) => {
            s.flow.dismiss();
            let last = s
                .workflow()
                .and_then(|w| w.steps.iter().max_by_key(|s| s.x));
            let (x, y) = last.map_or((0., 0.), |s| (s.x as f32 + STEP_W + 68., s.y as f32));
            let Some(mut step) = new_step(s, x, y) else {
                return;
            };
            step.agent = choice.agent;
            step.model = choice.model;
            step.effort = choice.effort;
            let x = step.x as f32;
            change(s, None, |w| w.steps.push(step));
            update_flow(s, FlowMsg::Fit);
            let shown = s.flow.size.0 - 32. - (x + STEP_W) * s.flow.zoom;
            s.flow.pan.0 = s.flow.pan.0.min(shown.round())
        }
        FlowMsg::Edit(id) => {
            let step = s
                .workflow()
                .and_then(|w| w.steps.iter().find(|s| s.id == id));
            let step = step.cloned();
            s.flow.dismiss();
            s.flow.step = step;
            s.focus(Focus::Menu("step"))
        }
        FlowMsg::Change(mut step) => {
            s.flow.menu = None;
            let old = s.flow.step.as_ref();
            step.account
                .take_if(|_| old.is_some_and(|old| old.agent != step.agent));
            s.flow.step = Some(step)
        }
        FlowMsg::Rank(aspect) => {
            s.ranks.aspect = aspect;
            rank_models(s)
        }
        FlowMsg::Skill(name) => {
            let name = name.trim().to_owned();
            if let Some(step) = &mut s.flow.step
                && !name.is_empty()
            {
                let before = step.skills.len();
                step.skills.retain(|skill| *skill != name);
                if step.skills.len() == before {
                    step.skills.push(name)
                }
            }
            s.flow.typed.clear()
        }
        FlowMsg::SaveStep => {
            if let Some(new) = s.flow.step.take() {
                change(s, None, |w| {
                    if let Some(step) = w.steps.iter_mut().find(|s| s.id == new.id) {
                        *step = new
                    }
                })
            }
            s.flow.dismiss()
        }
        FlowMsg::RemoveStep => {
            if let Some(gone) = s.flow.step.take() {
                change(s, None, |w| w.steps.retain(|s| s.id != gone.id))
            }
            s.flow.dismiss()
        }
        FlowMsg::Link(from, to) => {
            let Some(w) = s.workflow() else { return };
            let mut links = w.links.iter().zip(w.loops());
            let found = links.find(|(l, _)| l.from == from && l.to == to);
            let Some((link, back)) = found.map(|(l, back)| (l.clone(), back)) else {
                return;
            };
            s.flow.dismiss();
            s.flow.link = Some(LinkEdit {
                rounds: if link.rounds > 0 {
                    link.rounds.to_string()
                } else {
                    String::new()
                },
                subagents: link.subagents.to_string(),
                link,
                back,
                replaced: false,
            });
            s.focus(Focus::Menu("rounds"))
        }
        FlowMsg::Rounds(text) => {
            if let Some(edit) = &mut s.flow.link {
                edit.rounds = text;
                if let Some(rounds) = edit.count() {
                    edit.link.rounds = rounds;
                    store_link(s, Some(LinkField::Rounds))
                }
            }
        }
        FlowMsg::Exact(on) => {
            if let Some(edit) = &mut s.flow.link {
                edit.link.exact = on
            }
            store_link(s, None)
        }
        FlowMsg::Share(on) => {
            if let Some(edit) = &mut s.flow.link {
                edit.link.session = on
            }
            store_link(s, None)
        }
        FlowMsg::Tell(text) => {
            if let Some(edit) = &mut s.flow.link {
                edit.link.instructions = text
            }
            store_link(s, Some(LinkField::Instructions))
        }
        FlowMsg::Allow(on) => {
            if let Some(edit) = &mut s.flow.link {
                edit.link.subagents = if on { 3 } else { 0 };
                edit.subagents = edit.link.subagents.to_string()
            }
            store_link(s, None)
        }
        FlowMsg::Subagents(text) => {
            if let Some(edit) = &mut s.flow.link {
                edit.subagents = text;
                if let Some(most) = edit.most_subagents() {
                    edit.link.subagents = most;
                    store_link(s, Some(LinkField::Subagents))
                }
            }
        }
        FlowMsg::EndField => s.flow.typing = None,
        FlowMsg::RemoveLink(from, to) => {
            change(s, None, |w| {
                w.links.retain(|l| l.from != from || l.to != to)
            });
            s.flow.dismiss()
        }
        FlowMsg::Choose => s.flow.menu = Some(FlowMenu::Prompt),
        FlowMsg::Use(name) => {
            s.setup.orchestra = false;
            s.setup.workflow = name;
            s.flow.dismiss();
            s.composer.drafts.dirty = true;
            s.focus(Focus::Composer)
        }
    }
}
