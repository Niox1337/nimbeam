use super::*;
use nimbeam_locale::t;
#[derive(Default)]
pub struct ModelMenu {
    pub open: bool,
    pub custom: String,
    pub cached: Vec<Models>,
    pub listed: Vec<Models>,
    pub wanted: Option<Agent>,
    pub searching: bool,
}
pub enum ModelMsg {
    Open,
    Select(String),
    Effort(String),
    Edit(String),
    Apply,
}
pub fn model_list(s: &State) -> Models {
    models_of(s, s.setup.conductor)
}
pub fn models_of(s: &State, agent: Agent) -> Models {
    let mut list = s
        .models
        .cached
        .iter()
        .rev()
        .find(|l| l.agent == agent)
        .cloned()
        .unwrap_or_else(|| Models {
            agent,
            ..Default::default()
        });
    for found in s.models.listed.iter().filter(|l| l.agent == agent) {
        if !found.names.is_empty() {
            list.names.clone_from(&found.names)
        }
        if list.efforts.is_empty() {
            list.efforts.clone_from(&found.efforts)
        }
    }
    if agent == Agent::Claude && list.names.is_empty() {
        let usual = claude_models();
        (list.names, list.efforts) = (usual.names, usual.efforts)
    }
    list
}
/// The model and the effort that an agent uses when none is chosen, as far as they are known.
pub fn unchosen_model(s: &State, m: Member) -> (String, String) {
    let list = models_of(s, m.agent);
    if m.agent == Agent::Antigravity {
        let read = s.stage.usage.allowance(m).data.context;
        let read = read.map(|c| c.model).unwrap_or_default();
        let (base, level) = agy_parts(&read);
        let known = list.names.iter().find(|n| n.id == base);
        let known = known.or_else(|| list.names.iter().find(|n| agy_id(&n.name) == read));
        if let Some(known) = known {
            return (known.id.clone(), level.into());
        }
        if list.default.is_empty() {
            return (base.into(), level.into());
        }
        let (base, level) = agy_parts(&list.default);
        if !level.is_empty() {
            return (base.into(), level.into());
        }
    }
    if m.agent == Agent::Claude {
        let id = list.default.split('[').next().unwrap_or_default();
        let same = |n: &&ModelItem| {
            let unnamed = n.name == n.id && id.contains(&n.id);
            unnamed || n.id == id || id.strip_prefix("claude-") == Some(&agy_id(&n.name))
        };
        if let Some(known) = list.names.iter().find(same) {
            return (known.id.clone(), list.level);
        }
    }
    (list.default, list.level)
}
/// A model of an agent, when the lists have it.
pub fn known_model<'a>(s: &'a State, agent: Agent, model: &str) -> Option<&'a ModelItem> {
    let lists = s.models.listed.iter().chain(s.models.cached.iter().rev());
    let mut names = lists.filter(|l| l.agent == agent).flat_map(|l| &l.names);
    names.find(|m| m.id == model)
}
fn offers_models(s: &State, agent: Agent) -> bool {
    let mut lists = s.models.cached.iter().filter(|l| l.agent == agent);
    lists.any(|l| !l.names.is_empty() || !l.efforts.is_empty())
}
/// Whether the agent has not been asked for its models yet.
pub fn unlisted(s: &State, agent: Agent) -> bool {
    !s.models.listed.iter().any(|l| l.agent == agent)
        && (prints_models(agent) || !offers_models(s, agent))
}
/// Whether the agent has models to choose from, as far as it is known.
pub fn has_models(s: &State) -> bool {
    let a = s.setup.conductor;
    prints_models(a) || offers_models(s, a) || unlisted(s, a)
}
pub fn default_model(s: &mut State) {
    let choice = s.stage.default_choice(s.setup.conductor);
    s.setup.model = choice.model;
    s.setup.effort = choice.effort
}
/// The chosen model when the list does not have it.
fn typed_model(s: &State) -> String {
    let model = &s.setup.model;
    let listed = model_list(s).names.iter().any(|m| m.id == *model);
    if listed { String::new() } else { model.clone() }
}
fn take_typed(s: &mut State) {
    if !s.models.custom.is_empty() {
        s.setup.model.clone_from(&s.models.custom)
    }
}
pub fn update_model(s: &mut State, msg: ModelMsg) {
    let agent = s.setup.conductor;
    let selecting = matches!(msg, ModelMsg::Select(_));
    match msg {
        ModelMsg::Open => {
            if s.models.open
                || s.in_settings
                || !s.stage.available.contains(&s.setup.lead())
                || !has_models(s)
            {
                return;
            }
            s.choosing = false;
            s.popup = None;
            s.models.open = true;
            request_rankings(s);
            s.models.custom = typed_model(s);
            if unlisted(s, agent) {
                s.models.wanted = Some(agent)
            }
            s.focus(Focus::Menu("name"));
            return;
        }
        ModelMsg::Edit(change) => {
            s.models.custom = change;
            return;
        }
        ModelMsg::Apply => take_typed(s),
        ModelMsg::Select(id) => s.setup.model = id,
        ModelMsg::Effort(level) => {
            take_typed(s);
            s.setup.effort = level
        }
    }
    let levels = model_list(s).levels(&s.setup.model);
    if !levels.iter().any(|l| l.id == s.setup.effort) {
        s.setup.effort.clear()
    }
    if let Some(i) = s.at() {
        if s.stage.threads[i].conductor == agent || !s.stage.busy(s.stage.threads[i].id) {
            let t = &mut s.stage.threads[i];
            t.conductor = agent;
            t.account = s.setup.account;
            t.model.clone_from(&s.setup.model);
            t.effort.clone_from(&s.setup.effort);
            s.stage.saves.push(t.id)
        }
    } else {
        s.settings.choices.retain(|c| c.agent != agent);
        if !s.setup.model.is_empty() || !s.setup.effort.is_empty() {
            s.settings.choices.push(Choice {
                agent,
                model: s.setup.model.clone(),
                effort: s.setup.effort.clone(),
            })
        }
        s.stage.choices.clone_from(&s.settings.choices);
        s.save_settings = true
    }
    if selecting && !levels.is_empty() {
        s.models.custom.clear()
    } else {
        s.models.open = false;
        s.focus(Focus::Composer)
    }
}
pub fn keep_models(s: &mut State, dir: &str) {
    let mut changed = false;
    let cached = &mut s.models.cached;
    for mut list in take(&mut s.stage.offers) {
        let old = cached.iter().find(|old| old.agent == list.agent);
        if let Some(old) = old.filter(|_| list.default.is_empty()) {
            list.default.clone_from(&old.default);
            list.level.clone_from(&old.level)
        }
        // A run of these agents only tells the default.
        if let Some(old) = old.filter(|_| prints_models(list.agent) && list.names.is_empty()) {
            list.names.clone_from(&old.names);
            list.efforts.clone_from(&old.efforts)
        }
        if cached.contains(&list) {
            continue;
        }
        let n = cached.len();
        cached.retain(|old| old.agent != list.agent);
        if !list.names.is_empty() || !list.efforts.is_empty() || !list.default.is_empty() {
            cached.push(list);
            changed = true
        } else if n != cached.len() {
            changed = true
        }
    }
    if !changed {
        return;
    }
    if save_models(dir, cached).is_err() {
        s.notice = t!("The model list could not be saved.").into()
    }
    rank_models(s)
}
/// Takes what an agent answered, with the reason when it told nothing. Returns whom to ask next.
pub fn find_models(s: &mut State, result: Option<(Models, String)>) -> Option<Agent> {
    if let Some((list, fault)) = result {
        let agent = list.agent;
        s.models.searching = false;
        let found = !list.names.is_empty() || !prints_models(agent) && !list.efforts.is_empty();
        if !found && (s.models.open || s.flow.menu.is_some()) {
            s.notice = if fault.is_empty() {
                no_models(agent)
            } else {
                nimbeam_core::headline(&fault, 200)
            }
        }
        if found && prints_models(agent) {
            s.models.listed.push(list.clone());
            s.stage.offers.push(list);
            rank_models(s)
        } else if !prints_models(agent) && fault.is_empty() {
            if !found {
                s.models.listed.push(list.clone());
                if s.models.open && s.setup.conductor == agent {
                    s.models.open = false;
                    s.focus(Focus::Composer)
                }
            }
            s.stage.offers.push(list)
        }
        if s.models.wanted == Some(agent) {
            s.models.wanted = None
        }
        s.ranks.asking.retain(|&a| a != agent)
    }
    if s.models.searching {
        return None;
    }
    let agent = s.models.wanted.take().or_else(|| s.ranks.asking.pop())?;
    s.models.searching = true;
    Some(agent)
}
pub fn starred(s: &State, id: &str) -> bool {
    s.settings
        .favourites
        .iter()
        .any(|item| item.agent == s.setup.conductor && item.model == id)
}
pub fn star_model(s: &mut State, id: &str) {
    if !s.models.open || id.is_empty() {
        return;
    }
    let agent = s.setup.conductor;
    if starred(s, id) {
        s.settings
            .favourites
            .retain(|item| item.agent != agent || item.model != id)
    } else {
        s.settings.favourites.push(Choice {
            agent,
            model: id.into(),
            ..Default::default()
        })
    }
    s.save_settings = true
}
