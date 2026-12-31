use super::*;
use nimbeam_core::{Aspect, RankedModel, Rankings};

/// The models of the user in the order of one aspect.
#[derive(Default)]
pub struct Ranks {
    pub data: Rankings,
    pub aspect: Aspect,
    pub found: Vec<RankedModel>,
    /// Agents whose models have to be listed.
    pub asking: Vec<Agent>,
    /// The models were asked for since a conductor needs them.
    pub led: bool,
    /// The data is old and has to be read again.
    pub wanted: bool,
    /// When new data was last asked for.
    pub asked_ms: u64,
    /// How much of the new data is here, from 0 to 1, while it is read.
    pub loading: Option<f32>,
}

/// Sorts the models by the chosen aspect, and those a conductor chooses from.
pub fn rank_models(s: &mut State) {
    let agents = s.stage.agents().into_iter();
    let lists: Vec<_> = agents.map(|agent| models_of(s, agent)).collect();
    s.ranks.found = s.ranks.data.choices(s.ranks.aspect, &lists);
    let mut agents: Vec<_> = s.stage.available.iter().map(|m| m.agent).collect();
    agents.dedup();
    let lists: Vec<_> = agents.iter().map(|&agent| models_of(s, agent)).collect();
    let ranked = Aspect::ALL.map(|kind| (kind, s.ranks.data.choices(kind, &lists)));
    s.stage.ranked = ranked.into()
}

/// Asks for the models that are not known yet and for new data when the kept one is old.
pub fn open_ranks(s: &mut State) {
    let listed = |agent| s.models.listed.iter().any(|l| l.agent == agent);
    let asking = s.stage.agents().into_iter();
    let here = |agent| s.finding || s.installed.contains(&agent);
    let asking =
        asking.filter(|&a| matches!(a, Agent::Codex | Agent::Antigravity) && here(a) && !listed(a));
    s.ranks.asking = asking.collect();
    if s.models.wanted.is_none() {
        s.models.wanted = s.ranks.asking.pop()
    }
    request_rankings(s);
    rank_models(s)
}

pub fn request_rankings(s: &mut State) {
    s.ranks.wanted = s.ranks.loading.is_none() && !s.ranks.data.fresh(s.now_ms);
    if s.ranks.wanted {
        s.ranks.asked_ms = s.now_ms
    }
}
