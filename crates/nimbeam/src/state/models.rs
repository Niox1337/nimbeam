use super::*;
pub struct ModelMenu {
    pub open: bool,
    pub custom: String,
    pub cached: Vec<Models>,
    pub listed: Vec<Models>,
    pub wanted: Option<Agent>,
    pub searching: bool,
}
impl Default for ModelMenu {
    fn default() -> Self {
        Self {
            open: false,
            custom: String::new(),
            cached: vec![],
            listed: vec![claude_models()],
            wanted: None,
            searching: false,
        }
    }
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
    list
}
/// A model of an agent, when the lists have it.
pub fn known_model<'a>(s: &'a State, agent: Agent, model: &str) -> Option<&'a ModelItem> {
    let lists = s.models.listed.iter().chain(s.models.cached.iter().rev());
    let mut names = lists.filter(|l| l.agent == agent).flat_map(|l| &l.names);
    names.find(|m| m.id == model)
}
pub fn has_models(s: &State) -> bool {
    let a = s.setup.conductor;
    matches!(a, Agent::Claude | Agent::Codex | Agent::Antigravity)
        || s.models
            .cached
            .iter()
            .any(|l| l.agent == a && (!l.names.is_empty() || !l.efforts.is_empty()))
}
pub fn default_model(s: &mut State) {
    let choice = s.stage.default_choice(s.setup.conductor);
    s.setup.model = choice.model;
    s.setup.effort = choice.effort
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
            s.models.custom.clone_from(&s.setup.model);
            if matches!(agent, Agent::Codex | Agent::Antigravity)
                && !s.models.listed.iter().any(|l| l.agent == agent)
            {
                s.models.wanted = Some(agent)
            }
            s.focus(Focus::Menu("name"));
            return;
        }
        ModelMsg::Edit(change) => {
            s.models.custom = change;
            return;
        }
        ModelMsg::Apply => s.setup.model.clone_from(&s.models.custom),
        ModelMsg::Select(id) => s.setup.model = id,
        ModelMsg::Effort(level) => {
            s.setup.model.clone_from(&s.models.custom);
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
        s.models.custom.clone_from(&s.setup.model)
    } else {
        s.models.open = false;
        s.focus(Focus::Composer)
    }
}
pub fn keep_models(s: &mut State, dir: &str) {
    let mut changed = false;
    let cached = &mut s.models.cached;
    for list in take(&mut s.stage.offers) {
        if cached.contains(&list) {
            continue;
        }
        let n = cached.len();
        cached.retain(|old| old.agent != list.agent);
        if list.automatic || !list.names.is_empty() || !list.efforts.is_empty() {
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
        s.notice = "The model list could not be saved.".into()
    }
    rank_models(s)
}
pub fn find_models(s: &mut State, result: Option<Models>) -> Option<Agent> {
    if let Some(list) = result {
        let agent = list.agent;
        s.models.searching = false;
        if list.names.is_empty() {
            s.notice = format!("Could not list models for {}.", agent.label())
        } else {
            s.models.listed.push(list);
            rank_models(s)
        }
        if s.models.wanted == Some(agent) {
            s.models.wanted = None
        }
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
