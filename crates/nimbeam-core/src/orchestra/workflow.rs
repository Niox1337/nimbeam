use crate::*;
use nimbeam_locale::{mark, t, tr};
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Steps the user has connected on a canvas. Each step is a run of one agent.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Workflow {
    pub name: String,
    pub steps: Vec<Step>,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Step {
    /// The number links use for this step.
    pub id: u64,
    pub name: String,
    pub agent: Agent,
    /// Without an account, the one of the chat or the most used one runs the step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<u64>,
    /// An empty model or effort leaves the choice to the agent.
    pub model: String,
    pub effort: String,
    pub skills: Vec<String>,
    pub instructions: String,
    /// A step without a step before it goes on in the session of the chat.
    #[serde(skip_serializing_if = "is_default")]
    pub chat: bool,
    pub x: i64,
    pub y: i64,
}

/// The step `to` starts after the step `from`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Link {
    pub from: u64,
    pub to: u64,
    /// The most rounds of the loop this link closes. Zero on any other link.
    #[serde(skip_serializing_if = "is_default")]
    pub rounds: u64,
    /// The loop runs all its rounds, without a decision after each of them.
    #[serde(skip_serializing_if = "is_default")]
    pub exact: bool,
    /// The step `to` goes on in the session of the step `from`.
    #[serde(skip_serializing_if = "is_default")]
    pub session: bool,
    /// The most subagents the step `to` may use at the same time. Zero allows none.
    #[serde(skip_serializing_if = "is_default")]
    pub subagents: u64,
    /// What the step `to` is told when this link starts it.
    #[serde(skip_serializing_if = "is_default")]
    pub instructions: String,
}

/// The way back from the last part of a loop to its first one.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct Back {
    pub to: usize,
    pub limit: u64,
    /// The rounds that have ended.
    pub round: u64,
    #[serde(default)]
    pub exact: bool,
    #[serde(default)]
    pub session: bool,
    #[serde(default)]
    pub subagents: u64,
    #[serde(default)]
    pub instructions: String,
}

pub const MOST_ROUNDS: u64 = 99;
pub const MOST_SUBAGENTS: u64 = 99;

/// Whether `to` can be reached from `from` along `next`.
pub(super) fn reaches<T>(next: &[T], from: usize, to: usize) -> bool
where
    for<'a> &'a T: IntoIterator<Item = &'a usize>,
{
    let mut seen = vec![false; next.len()];
    let mut open = vec![from];
    while let Some(k) = open.pop() {
        if k == to {
            return true;
        }
        if !std::mem::replace(&mut seen[k], true) {
            open.extend(&next[k])
        }
    }
    false
}

impl Workflow {
    fn place(&self, id: u64) -> Option<usize> {
        self.steps.iter().position(|s| s.id == id)
    }

    /// The links that lead back and close a loop. Links with a number of rounds are looked at last.
    pub fn loops(&self) -> Vec<bool> {
        let mut next = vec![Vec::new(); self.steps.len()];
        let mut back = vec![false; self.links.len()];
        for counted in [false, true] {
            for (k, link) in self.links.iter().enumerate() {
                let (Some(from), Some(to)) = (self.place(link.from), self.place(link.to)) else {
                    continue;
                };
                if (link.rounds > 0) != counted {
                    continue;
                }
                back[k] = reaches(&next, to, from);
                if !back[k] {
                    next[from].push(to)
                }
            }
        }
        back
    }

    /// Whether a new link would close a loop.
    pub fn closes(&self, from: u64, to: u64) -> bool {
        let mut next = self.clone();
        next.links.push(Link {
            from,
            to,
            rounds: 1,
            ..Default::default()
        });
        next.loops().pop().unwrap_or_default()
    }

    /// Drops links without a step or with a twin, and the rounds of links that close no loop.
    /// A step keeps one way back. A session goes to one step of the same agent, and one step takes one.
    pub fn tidy(&mut self) {
        let ids: HashSet<_> = self.steps.iter().map(|s| s.id).collect();
        let mut seen = HashSet::new();
        self.links.retain(|l| {
            ids.contains(&l.from) && ids.contains(&l.to) && seen.insert((l.from, l.to))
        });
        let mut back = self.loops().into_iter();
        for link in &mut self.links {
            link.subagents = link.subagents.min(MOST_SUBAGENTS);
            if !back.next().unwrap_or_default() {
                link.rounds = 0;
                link.exact = false
            }
        }
        let mut back = self.loops().into_iter();
        let mut ends = HashSet::new();
        self.links
            .retain(|l| !back.next().unwrap_or_default() || ends.insert(l.from));
        let agents: HashMap<_, _> = self.steps.iter().map(|s| (s.id, s.agent)).collect();
        let back = self.loops();
        let (mut gives, mut takes) = (HashSet::new(), HashSet::new());
        for (link, back) in self.links.iter_mut().zip(&back).filter(|(l, _)| l.session) {
            link.session = agents[&link.from] == agents[&link.to]
                && (*back || !gives.contains(&link.from) && !takes.contains(&link.to));
            if link.session && !back {
                gives.insert(link.from);
                takes.insert(link.to);
            }
        }
        let later: HashSet<_> = self
            .links
            .iter()
            .zip(back)
            .filter_map(|(l, back)| (!back).then_some(l.to))
            .collect();
        let mut chat = true;
        for step in self.steps.iter_mut().filter(|s| s.chat) {
            step.chat = chat && !later.contains(&step.id);
            chat &= !step.chat
        }
    }

    /// Why this workflow cannot run.
    pub fn problem(&self) -> Option<&'static str> {
        let mut ids = HashSet::new();
        if self.steps.is_empty() {
            return Some(mark!("Add a step first"));
        }
        if !self.steps.iter().all(|s| ids.insert(s.id)) {
            return Some(mark!("Two steps have the same id"));
        }
        let mut back = self.loops().into_iter();
        let open = |l: &Link| back.next().unwrap_or_default() && l.rounds == 0;
        self.links
            .iter()
            .any(open)
            .then_some(mark!("Set the most rounds of each loop"))
    }

    /// The parts of a run, each after the parts it waits for.
    pub fn parts(&self, folder: &str) -> Result<Vec<Part>, &'static str> {
        let mut flow = self.clone();
        flow.tidy();
        if let Some(problem) = flow.problem() {
            return Err(problem);
        }
        let back = flow.loops();
        let forward: Vec<_> = flow.links.iter().zip(&back).collect();
        let mut order: Vec<usize> = Vec::with_capacity(flow.steps.len());
        while order.len() < flow.steps.len() {
            let ready = (0..flow.steps.len()).find(|k| {
                let id = flow.steps[*k].id;
                !order.contains(k)
                    && forward.iter().all(|(l, back)| {
                        **back || l.to != id || order.iter().any(|&o| flow.steps[o].id == l.from)
                    })
            });
            order.push(ready.ok_or(mark!("The steps wait for each other"))?)
        }
        let at = |id: u64| order.iter().position(|&o| flow.steps[o].id == id);
        let parts = order.iter().map(|&k| {
            let step = &flow.steps[k];
            let ways = forward
                .iter()
                .filter(|(l, back)| !**back && l.to == step.id);
            let subagents = ways.clone().map(|(l, _)| l.subagents).max();
            let told = ways
                .clone()
                .filter(|(l, _)| !l.instructions.trim().is_empty())
                .filter_map(|(l, _)| Some((at(l.from)?, l.instructions.clone())));
            let heir = forward
                .iter()
                .find(|(l, back)| !**back && l.session && l.from == step.id);
            let way_back = forward.iter().find(|(l, back)| **back && l.from == step.id);
            Part {
                title: step.title().into(),
                agent: step.agent,
                account: step.account,
                model: step.model.clone(),
                effort: step.effort.clone(),
                prompt: step.brief(folder),
                cue: ways.filter_map(|(l, _)| at(l.from)).collect(),
                told: told.collect(),
                subagents,
                heir: heir.and_then(|(l, _)| at(l.to)),
                chat: step.chat,
                back: way_back.and_then(|(l, _)| {
                    Some(Back {
                        to: at(l.to)?,
                        limit: l.rounds.min(MOST_ROUNDS),
                        round: 0,
                        exact: l.exact,
                        session: l.session,
                        subagents: l.subagents,
                        instructions: l.instructions.clone(),
                    })
                }),
                ..Default::default()
            }
        });
        Ok(parts.collect())
    }
}

impl Part {
    /// The most subagents this part may use, or nothing where no link sets it.
    pub(super) fn allowance(&self, score: &[Part]) -> Option<u64> {
        let back = self.source.and_then(|from| score.get(from)?.back.as_ref());
        back.map(|b| b.subagents).or(self.subagents)
    }

    /// What the links that started this part tell it.
    fn link_note(&self, score: &[Part]) -> String {
        let mut out = String::new();
        let mut tell = |from: usize, text: &str| {
            if let Some(part) = score.get(from)
                && !text.trim().is_empty()
            {
                let (title, text) = (&part.title, text.trim());
                out.push_str(&format!(
                    "\n\nInstructions for what you take over from \"{title}\":\n{text}"
                ))
            }
        };
        let source = self.source.and_then(|from| Some((from, score.get(from)?)));
        if let Some((from, Some(back))) = source.map(|(from, last)| (from, &last.back)) {
            tell(from, &back.instructions)
        } else {
            for (from, text) in &self.told {
                tell(*from, text)
            }
        }
        out
    }
}

impl Step {
    pub fn title(&self) -> &str {
        if self.name.trim().is_empty() {
            self.agent.label()
        } else {
            self.name.trim()
        }
    }

    fn brief(&self, folder: &str) -> String {
        let mut out = format!("You run the step \"{}\" of a workflow.", self.title());
        let task = self.instructions.trim();
        if !task.is_empty() {
            out.push_str("\n\nYour task in this step:\n");
            out.push_str(task)
        }
        if !self.skills.is_empty() {
            out.push_str("\n\nUse these skills. Read each one first and follow it:");
            for name in &self.skills {
                out.push_str("\n- ");
                out.push_str(name);
                if let Some(path) = skill_file(name, folder) {
                    out.push_str(&format!(" ({path})"))
                }
            }
        }
        out
    }
}

/// Where agents keep skills, below a project or the home folder.
const SKILL_FOLDERS: [&str; 8] = [
    ".agents/skills",
    ".claude/skills",
    ".codex/skills",
    ".gemini/skills",
    ".opencode/skills",
    ".config/opencode/skills",
    ".copilot/skills",
    ".pi/agent/skills",
];

fn skill_roots(folder: &str) -> Vec<String> {
    let folder = (!folder.is_empty() && !remote::is_remote(folder)).then(|| folder.to_owned());
    let homes = folder.into_iter().chain(crate::runtime::locate::home_dir());
    homes
        .flat_map(|home| SKILL_FOLDERS.map(|name| format!("{home}/{name}")))
        .collect()
}

fn skill_file(name: &str, folder: &str) -> Option<String> {
    if remote::is_remote(folder) || name.contains(['/', '\\']) || name.starts_with('.') {
        return None;
    }
    let files = skill_roots(folder).into_iter();
    files
        .map(|root| format!("{root}/{name}/SKILL.md"))
        .find(|path| Path::new(path).is_file())
}

/// The names of the skills in a project and in the home folder.
pub fn skill_names(folder: &str) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    for root in skill_roots(folder) {
        for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !name.starts_with('.') && entry.path().join("SKILL.md").is_file() {
                names.insert(name);
            }
        }
    }
    names.into_iter().collect()
}

/// The parts of the loop that part `last` closes, or nothing when it closes none.
pub(crate) fn round_parts(score: &[Part], last: usize) -> Vec<usize> {
    let Some(first) = score.get(last).and_then(|p| p.back.as_ref()).map(|b| b.to) else {
        return Vec::new();
    };
    if first >= score.len() {
        return Vec::new();
    }
    let mut next = vec![Vec::new(); score.len()];
    for (p, part) in score.iter().enumerate() {
        for &from in part.cue.iter().filter(|&&from| from < score.len()) {
            next[from].push(p)
        }
    }
    (0..score.len())
        .filter(|&p| reaches(&next, first, p) && reaches(&next, p, last))
        .collect()
}

/// Whether part `p` runs in a later round of a loop.
fn again_in(score: &[Part], p: usize) -> bool {
    score.iter().enumerate().any(|(last, end)| {
        end.back.as_ref().is_some_and(|b| b.round > 0) && round_parts(score, last).contains(&p)
    })
}

const AGAIN: &str = "LOOP: again";
const DONE: &str = "LOOP: done";

/// What a part is told about the rounds of its loops. The results in the session `known` are left out.
pub(super) fn round_note(score: &[Part], p: usize, known: &str) -> String {
    let mut out = String::new();
    for (k, last) in score.iter().enumerate() {
        let Some(back) = last.back.as_ref().filter(|b| b.to == p && b.round > 0) else {
            continue;
        };
        // Another loop from this part may have ended before.
        let source = score[p].source;
        if source.is_some_and(|from| !round_parts(score, k).contains(&from)) {
            continue;
        }
        let most = if back.exact { "" } else { "at most " };
        let round = back.round + 1;
        out.push_str(&format!(
            "\n\nThis is round {round} of {most}{}.",
            back.limit
        ));
        if known.is_empty() || last.session != known {
            out.push_str(&format!(
                " The last round ended with this result of \"{}\":\n{}",
                last.title, last.result
            ))
        }
    }
    let part = &score[p];
    let own_loop = part.back.as_ref().is_some_and(|b| b.to == p);
    if known.is_empty() && !part.result.is_empty() && !own_loop {
        out.push_str("\n\nYour own result of the last round:\n");
        out.push_str(&part.result)
    }
    if let Some(back) = &part.back
        && !back.exact
        && back.round + 1 < back.limit
        && let Some(first) = score.get(back.to)
    {
        out.push_str(&format!(
            "\n\nYou decide whether the work goes back to the step \"{}\". This is round {} of at most {}. End with the line \"{AGAIN}\" if another round is needed, or \"{DONE}\" if not.",
            first.title,
            back.round + 1,
            back.limit
        ))
    }
    out
}

/// Takes the decision off the end of a result.
fn again(result: &mut String) -> bool {
    let text = result.trim_end();
    let start = text.rfind('\n').map_or(0, |k| k + 1);
    let word = text[start..].trim_matches(|c: char| !c.is_alphanumeric());
    let again = word.eq_ignore_ascii_case(AGAIN);
    if again || word.eq_ignore_ascii_case(DONE) {
        result.truncate(start);
        result.truncate(result.trim_end().len())
    }
    again
}

/// Lets the part `to` go on in the session of the part `from`.
fn pass_on(score: &mut [Part], from: usize, to: usize, session: String) {
    let member = (score[from].agent, score[from].account);
    if let Some(part) = score.get_mut(to).filter(|p| (p.agent, p.account) == member) {
        part.session = session
    }
}

/// Hands the session of the ended part `p` to the part that goes on in it.
pub(super) fn hand_over(score: &mut [Part], p: usize) {
    if let Some(heir) = score[p].heir {
        let session = score[p].session.clone();
        pass_on(score, p, heir, session)
    }
}

/// Counts the round that part `last` has ended, and lets its loop start again if it asks for it.
pub(super) fn end_round(score: &mut [Part], last: usize) {
    let part = &mut score[last];
    let Some(back) = &mut part.back else { return };
    back.round += 1;
    let more = back.round < back.limit;
    let asked = back.exact || again(&mut part.result);
    if !(asked && more) {
        return;
    }
    if back.session {
        let (to, session) = (back.to, part.session.clone());
        pass_on(score, last, to, session)
    }
    let round = round_parts(score, last);
    let first = score[last].back.as_ref().map(|b| b.to);
    for &p in &round {
        let part = &mut score[p];
        part.placed = false;
        part.source = (Some(p) == first).then_some(last);
        part.status = PartStatus::Waiting;
        part.activity.clear();
        if p != last
            && let Some(inner) = part.back.as_mut().filter(|b| round.contains(&b.to))
        {
            inner.round = 0
        }
    }
}

impl Stage {
    /// Starts a workflow for the last prompt of a thread.
    /// An `automatic` one keeps its mode when the mode of the thread changes.
    pub(super) fn begin_workflow(&mut self, i: usize, name: &str, automatic: bool) {
        let t = &self.threads[i];
        let flow = self.workflows.iter().find(|w| w.name == name);
        let parts = match flow {
            Some(flow) => flow.parts(&t.folder),
            None => Err(mark!("It is no longer in the settings")),
        };
        let (id, lead) = (t.id, t.conductor);
        self.saves.push(id);
        self.enclosed.remove(&id);
        let parts = match parts {
            Ok(parts) => parts,
            Err(why) => {
                let text = t!(
                    "The workflow \"{name}\" did not start. {why}.",
                    name,
                    why = tr(why)
                );
                self.threads[i].push(EntryKind::Fault, lead, text);
                self.news.push((id, News::Failed));
                return;
            }
        };
        super::score::show_score(
            &mut self.threads[i],
            lead,
            parts,
            &t!("Workflow {name}", name),
        );
        let t = &mut self.threads[i];
        t.workflow = name.into();
        t.leave_copies();
        let mode = automatic.then_some(t.mode);
        for p in 0..t.score.len() {
            let account = self.part_member(i, p).account;
            let part = &mut self.threads[i].score[p];
            part.account = Some(account);
            part.mode = mode;
            self.renew(i, p)
        }
        self.threads[i].phase = Phase::Playing;
        self.limited_ns.remove(&id);
        super::score::advance(self, i);
        if !self.busy(id) {
            self.news.push((id, News::Failed))
        }
    }

    /// Sets the session a part starts in, before it has run.
    pub(super) fn renew(&mut self, i: usize, p: usize) {
        let t = &mut self.threads[i];
        let part = &t.score[p];
        let chat = part.chat && part.cue.is_empty();
        t.score[p].session = if chat {
            t.session(part.agent, part.account.unwrap_or_default())
                .into()
        } else {
            String::new()
        };
        for from in t.score[p].cue.clone() {
            if t.score[from].heir == Some(p) && t.score[from].status == PartStatus::Done {
                hand_over(&mut t.score, from)
            }
        }
    }

    /// The prompt of a step in its session, and the whole one for a session of its own.
    pub(super) fn step_prompts(&self, i: usize, p: usize) -> (String, String) {
        let t = &self.threads[i];
        let part = &t.score[p];
        let ask = |mut prompt: String, seen| {
            prompt.push_str("\n\nThe request of the user for the whole workflow:\n");
            prompt.push_str(&t.score_request(seen));
            prompt
        };
        let subagents = match t.score[p].allowance(&t.score) {
            None => String::new(),
            Some(0) => "\n\nDo not use subagents in this step.".into(),
            Some(1) => "\n\nYou may use subagents in this step, at most 1 at a time.".into(),
            Some(n) => {
                format!("\n\nYou may use subagents in this step, at most {n} at the same time.")
            }
        };
        let note = part.link_note(&t.score) + &t.place_note(p) + &subagents;
        let whole = ask(part_prompt(&t.score, p, "") + &note, 0);
        if part.session.is_empty() {
            return (whole, String::new());
        }
        let mut prompt = part_prompt(&t.score, p, &part.session) + &note;
        let account = part.account.unwrap_or_default();
        let first = part.chat && part.cue.is_empty() && !again_in(&t.score, p);
        if first {
            prompt = ask(prompt, t.known(part.agent, account))
        }
        (prompt, whole)
    }

    /// Shows the results of the last steps as replies. The chat goes on in the session of a single last step.
    pub(super) fn end_workflow(&mut self, i: usize) {
        let t = &mut self.threads[i];
        t.phase = Phase::Idle;
        let waited: HashSet<_> = t.score.iter().flat_map(|p| p.cue.iter().copied()).collect();
        let ends = t.score.iter().enumerate();
        let replies: Vec<_> = ends
            .filter(|(p, part)| !waited.contains(p) && !part.result.trim().is_empty())
            .map(|(_, part)| (part.agent, part.result.clone()))
            .collect();
        for (agent, text) in replies {
            t.push(EntryKind::Reply, agent, text)
        }
        let mut ends = (0..t.score.len()).filter(|p| !waited.contains(p));
        if let (Some(p), None) = (ends.next(), ends.next())
            && !t.score[p].session.is_empty()
        {
            let part = &t.score[p];
            let (agent, account) = (part.agent, part.account.unwrap_or_default());
            let session = part.session.clone();
            t.remember(agent, session, account);
            t.fork.take_if(|f| f.agent == agent && f.account == account);
            t.mark_seen(agent, account)
        }
        let known = |id: &str| {
            t.sessions.iter().any(|s| s == id) || t.others.iter().any(|k| k.session == id)
        };
        let told = std::mem::take(&mut t.told);
        t.told = told.into_iter().filter(|(id, _)| known(id)).collect()
    }
}
