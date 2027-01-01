use super::{
    score::{advance, part_job, start_part},
    workflow::{hand_over, reaches, round_parts},
};
use crate::*;
use nimbeam_locale::{mark, t, tr};
use std::collections::{BTreeMap, BTreeSet};

/// The copies of the project in which the steps of a workflow run at the same time.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Lanes {
    /// The commit with the last known content of the project.
    pub trunk: String,
    /// The copies by the first part that runs in them.
    pub copies: BTreeMap<usize, Lane>,
    /// The folder cannot be copied, so one step runs at a time.
    pub single: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Lane {
    pub root: String,
    /// The folder in the copy that matches the project folder.
    pub folder: String,
    /// The commit with the last known content of the copy.
    pub head: String,
    /// The copy has changes the project may not have.
    pub open: bool,
    /// The setup of the project has run in the copy.
    pub ready: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<Conflict>,
}

/// Files of a copy in which its changes and those of other steps do not fit together.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Conflict {
    pub files: Vec<String>,
    pub mark: String,
    /// The agent has had its turn to resolve them.
    pub tried: bool,
}

/// Work on the copies of a thread before a part can start, or after the last one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preparation {
    pub thread: u64,
    pub part: Option<usize>,
    pub step: PreparationStep,
    /// The user has stopped the run.
    pub halted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreparationStep {
    Merge,
    Merging,
    Setup,
    SettingUp,
}
use PreparationStep::*;

/// The parts each part waits for. One that waits for a part of a loop it is outside of waits for its end.
/// Of two loops that would wait for each other, the one that ends at the earlier part runs first.
pub(super) fn waits(score: &[Part]) -> Vec<BTreeSet<usize>> {
    let n = score.len();
    let cues = score.iter().map(|part| part.cue.iter().copied());
    let mut out: Vec<BTreeSet<_>> = cues.map(|c| c.filter(|&k| k < n).collect()).collect();
    for last in (0..n).filter(|&k| score[k].back.is_some()) {
        let round = round_parts(score, last);
        for (p, part) in score.iter().enumerate() {
            if !round.contains(&p)
                && part.cue.iter().any(|from| round.contains(from))
                && !reaches(&out, last, p)
            {
                out[p].insert(last);
            }
        }
    }
    out
}

/// The copy each part runs in, by the first part in it, or nothing for the project folder.
/// Only parts that can run at the same time as another one have a copy.
fn lanes(waits: &[BTreeSet<usize>]) -> Vec<Option<usize>> {
    let n = waits.len();
    let mut related = vec![1; n];
    let mut next = vec![0; n];
    for (p, from) in waits.iter().enumerate() {
        let mut seen = vec![false; n];
        let mut open: Vec<_> = from.iter().copied().collect();
        for &k in from {
            next[k] += 1
        }
        while let Some(k) = open.pop() {
            if !std::mem::replace(&mut seen[k], true) {
                related[p] += 1;
                related[k] += 1;
                open.extend(&waits[k])
            }
        }
    }
    let place = |p: usize| {
        let mut p = p;
        // A part that alone follows another one stays in its copy.
        for _ in 0..n {
            match waits[p].first() {
                Some(&k) if waits[p].len() == 1 && next[k] == 1 && related[k] < n => p = k,
                _ => break,
            }
        }
        p
    };
    let lane = |p| (related[p] < n).then(|| place(p));
    (0..n).map(lane).collect()
}

impl Lanes {
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn open(&self) -> bool {
        self.copies.values().any(|lane| lane.open)
    }
}

impl Thread {
    /// The copy each part of the score runs in.
    pub fn part_lanes(&self) -> Vec<Option<usize>> {
        let plain = self.lanes.copies.is_empty()
            && (self.lanes.single || self.run_mode() == Mode::ReadOnly);
        if plain {
            vec![None; self.score.len()]
        } else {
            lanes(&waits(&self.score))
        }
    }

    fn lane(&self, p: usize) -> Option<&Lane> {
        if self.lanes.copies.is_empty() {
            return None;
        }
        let lane = self.part_lanes().get(p).copied().flatten()?;
        self.lanes.copies.get(&lane)
    }

    /// Whether part `p` is the one that has to resolve the conflicts of its copy.
    pub fn resolves(&self, p: usize) -> bool {
        self.lane(p).is_some_and(|lane| lane.conflict.is_some())
    }

    /// Whether every step has ended and their copies are still there.
    pub fn unmerged(&self) -> bool {
        super::score::all_done(&self.score) && !self.lanes.copies.is_empty()
    }

    /// Forgets the copies of the last run and names those with changes the project does not have.
    pub(super) fn leave_copies(&mut self) {
        for lane in std::mem::take(&mut self.lanes).copies.into_values() {
            if lane.open {
                let folder = remote::shown_folder(&lane.folder);
                let text = t!("The changes in {folder} were not merged", folder);
                self.push(EntryKind::Step, self.conductor, text)
            }
        }
    }

    /// The folder in which part `p` works.
    pub fn part_folder(&self, p: usize) -> &str {
        self.lane(p).map_or(&self.folder, |lane| &lane.folder)
    }

    /// Whether part `p` starts from the project, and the copies it starts from.
    fn origins(&self, lanes: &[Option<usize>], p: usize) -> (bool, BTreeSet<usize>) {
        let part = &self.score[p];
        let one = part.source.map(|from| BTreeSet::from([from]));
        let from = one.unwrap_or_else(|| waits(&self.score).swap_remove(p));
        let project = from.is_empty() || from.iter().any(|&f| lanes[f].is_none());
        (project, from.iter().filter_map(|&f| lanes[f]).collect())
    }

    /// What a step is told about its folder.
    pub(super) fn place_note(&self, p: usize) -> String {
        let project = remote::own_path(&self.folder);
        match self.lane(p) {
            Some(lane) => format!(
                "\n\nYou work in {}, a copy of the project. Other steps work in copies of their own at the same time. Change files only in your copy and not in {project}. The changes of all steps are merged afterwards, so do not commit them.",
                remote::own_path(&lane.folder)
            ),
            None if !self.score[p].session.is_empty() && !self.lanes.trunk.is_empty() => {
                format!(
                    "\n\nYou work in {project} now. The changes of the steps before are merged there."
                )
            }
            None => String::new(),
        }
    }

    fn merge_for(&self, part: Option<usize>) -> CopyMerge {
        let lanes = self.part_lanes();
        let copies = &self.lanes.copies;
        let own = part.and_then(|p| Some((p, lanes[p]?)));
        let source = |k: &usize| {
            let lane = copies.get(k)?;
            let mark = lane.conflict.as_ref().map(|c| c.mark.clone());
            Some(Source {
                lane: *k,
                root: lane.root.clone(),
                head: lane.head.clone(),
                mark: mark.unwrap_or_default(),
            })
        };
        let (project, from, goal) = match own {
            Some((p, lane)) => {
                let (project, from) = self.origins(&lanes, p);
                let project = project || from.iter().any(|k| !copies.contains_key(k));
                (project, from, Goal::Copy(source(&lane)))
            }
            None => {
                let open = copies.iter().filter(|(_, lane)| lane.open);
                let last = part.is_none();
                let all = copies.keys().filter(|_| last).filter_map(source);
                (
                    true,
                    open.map(|(&k, _)| k).collect(),
                    Goal::Project(all.collect()),
                )
            }
        };
        CopyMerge {
            thread: self.id,
            trunk: self.lanes.trunk.clone(),
            project,
            sources: from.iter().filter_map(source).collect(),
            goal,
        }
    }
}

fn conflict_prompt(folder: &str, files: &[String]) -> String {
    let mut out = format!(
        "Your changes and those of other steps do not fit together. The files in {} now hold both sides. Resolve the conflicts in these files and keep what both sides want to do:",
        remote::own_path(folder)
    );
    for name in files {
        out.push_str("\n- ");
        out.push_str(name)
    }
    out.push_str("\n\nGit marks the conflicts in the files. A file without marks was removed, renamed or replaced on one side, so decide which state is right. Remove all marks, check the result and do not commit. End with a short report.");
    out
}

impl Stage {
    fn preparing(&self, thread: u64, part: Option<usize>) -> bool {
        let same = |w: &Preparation| w.thread == thread && w.part == part;
        self.preparations.iter().any(same)
    }

    fn await_step(&mut self, i: usize, part: Option<usize>, step: PreparationStep) {
        let t = &mut self.threads[i];
        if let Some(p) = part {
            let copied = t.part_lanes()[p].is_some();
            let part = &mut t.score[p];
            part.status = PartStatus::Playing;
            part.activity = match step {
                Setup | SettingUp => mark!("Setting up the copy"),
                _ if copied => mark!("Copying the project"),
                _ => mark!("Merging the changes"),
            }
            .into()
        }
        self.preparations.push(Preparation {
            thread: t.id,
            part,
            step,
            halted: false,
        })
    }

    /// Queues what part `p` needs before it can start. Returns whether there is something.
    pub(super) fn prepare(&mut self, i: usize, p: usize) -> bool {
        let t = &self.threads[i];
        let lanes = t.part_lanes();
        let step = if t.score[p].placed {
            t.lane(p).is_some_and(|lane| !lane.ready).then_some(Setup)
        } else if let Some(lane) = lanes[p] {
            let (project, from) = t.origins(&lanes, p);
            let same = !project && from.len() == 1 && from.contains(&lane);
            let copied = t.lanes.copies.contains_key(&lane);
            (!same || !copied).then_some(Merge)
        } else {
            t.lanes.open().then_some(Merge)
        };
        if let Some(step) = step {
            self.await_step(i, Some(p), step)
        }
        step.is_some()
    }

    /// Queues the merge of the last steps into the project, which removes the copies.
    pub(super) fn merge_ends(&mut self, i: usize) {
        let t = &self.threads[i];
        if t.unmerged() && !self.preparing(t.id, None) {
            self.await_step(i, None, Merge)
        }
    }

    /// The merges to start now, each with the folder of its project. A thread has one at a time.
    pub fn next_merges(&mut self) -> Vec<(String, CopyMerge)> {
        let mut out: Vec<(String, CopyMerge)> = Vec::new();
        let waiting: BTreeSet<_> = self.preparations.iter().map(|w| w.thread).collect();
        for id in waiting {
            let mine = |w: &Preparation| w.thread == id;
            if self
                .preparations
                .iter()
                .any(|w| mine(w) && w.step == Merging)
            {
                continue;
            }
            let Some(i) = self.find(id) else {
                self.preparations.retain(|w| !mine(w));
                continue;
            };
            let t = &self.threads[i];
            let works = self.preparations.iter_mut();
            let next = works
                .filter(|w| mine(w) && w.step == Merge)
                .map(|w| (t.merge_for(w.part), w))
                // A copy with one origin is made before a conflict can change that origin.
                .min_by_key(|(merge, _)| merge.sources.len());
            if let Some((merge, work)) = next {
                work.step = Merging;
                out.push((t.folder.clone(), merge))
            }
        }
        out
    }

    /// Takes in the result of a merge and goes on with the part that waited for it.
    pub fn merged(&mut self, done: Merged) {
        let mine = |w: &Preparation| w.thread == done.thread && w.step == Merging;
        let Some(k) = self.preparations.iter().position(mine) else {
            return;
        };
        let mut work = self.preparations.remove(k);
        work.halted |= self.stops.contains(&done.thread);
        let Some(i) = self.find(done.thread) else {
            return;
        };
        self.saves.push(done.thread);
        let t = &mut self.threads[i];
        let own = work.part.and_then(|p| t.part_lanes()[p]);
        t.lanes.trunk = done.trunk;
        let merged = matches!(done.result, MergeResult::Done(_));
        for (lane, head) in done.heads {
            if let Some(lane) = t.lanes.copies.get_mut(&lane) {
                lane.open |= lane.head != head;
                lane.head = head;
                lane.conflict.take_if(|_| merged);
            }
        }
        let kept = t.lanes.copies.values();
        let kept: Vec<_> = kept
            .filter(|lane| done.kept.contains(&lane.root))
            .map(|lane| {
                let folder = remote::shown_folder(&lane.folder);
                t!(
                    "The copy in {folder} stays because it may have newer changes",
                    folder
                )
            })
            .collect();
        for text in kept {
            t.push(EntryKind::Step, t.conductor, text)
        }
        match done.result {
            MergeResult::Done(copy) => {
                if let (Some(lane), Some(copy)) = (own, copy) {
                    let known = t.lanes.copies.get(&lane);
                    let ready = known.is_some_and(|l| l.ready && l.root == copy.root);
                    let lane = t.lanes.copies.entry(lane).or_default();
                    *lane = Lane {
                        root: copy.root,
                        folder: copy.folder,
                        head: copy.head,
                        open: true,
                        ready,
                        conflict: None,
                    }
                } else {
                    for lane in t.lanes.copies.values_mut() {
                        lane.open = false
                    }
                }
                let Some(p) = work.part else {
                    t.lanes = Lanes::default();
                    if t.workflow.is_empty() && !work.halted {
                        advance(self, i);
                        return;
                    }
                    return self.close_workflow(i, work.halted);
                };
                t.score[p].placed = true;
                if work.halted {
                    t.score[p].status = PartStatus::Stopped;
                    self.rest(i, Outcome::Stopped)
                } else if !self.prepare(i, p) {
                    start_part(self, i, p)
                }
            }
            MergeResult::Conflict { lane, files, mark } => self.clash(i, &work, lane, files, mark),
            MergeResult::Unfit(reason) if t.lanes.copies.is_empty() => {
                t.lanes.single = true;
                let lead = t.conductor;
                t.push(
                    EntryKind::Step,
                    lead,
                    t!(
                        "Steps run one after another because {reason}",
                        reason = tr(&reason)
                    ),
                );
                let id = t.id;
                let (own, rest) = std::mem::take(&mut self.preparations)
                    .into_iter()
                    .partition(|w| w.thread == id);
                self.preparations = rest;
                let status = if work.halted {
                    PartStatus::Stopped
                } else {
                    PartStatus::Waiting
                };
                let own: Vec<Preparation> = own;
                for p in own.iter().chain([&work]).filter_map(|w| w.part) {
                    self.threads[i].score[p].status = status
                }
                if work.halted {
                    self.rest(i, Outcome::Stopped)
                } else {
                    advance(self, i);
                }
            }
            MergeResult::Unfit(text) | MergeResult::Failed(text) => {
                self.unprepared(i, work.part, text)
            }
        }
    }

    /// The setup of a copy has ended, with the reason if it failed.
    pub fn copy_ready(&mut self, thread: u64, p: usize, result: Result<(), String>) {
        self.preparations
            .retain(|w| w.thread != thread || w.part != Some(p));
        let Some(i) = self.find(thread) else { return };
        self.saves.push(thread);
        if let Err(text) = result {
            return self.unprepared(i, Some(p), text);
        }
        let t = &mut self.threads[i];
        if let Some(lane) = t.part_lanes()[p]
            && let Some(lane) = t.lanes.copies.get_mut(&lane)
        {
            lane.ready = true
        }
        start_part(self, i, p)
    }

    /// The setups to start now: the thread, the part and the folder of the copy.
    pub fn next_setups(&mut self) -> Vec<(u64, usize, String)> {
        let mut out = Vec::new();
        for work in self.preparations.iter_mut().filter(|w| w.step == Setup) {
            work.step = SettingUp;
            let t = self.threads.iter().find(|t| t.id == work.thread);
            if let (Some(t), Some(p)) = (t, work.part) {
                out.push((t.id, p, t.part_folder(p).to_owned()))
            }
        }
        out
    }

    fn unprepared(&mut self, i: usize, part: Option<usize>, text: String) {
        let t = &mut self.threads[i];
        if let Some(p) = part {
            t.score[p].status = PartStatus::Failed;
            t.score[p].result = text
        } else {
            let lead = t.conductor;
            t.push(EntryKind::Fault, lead, text)
        }
        self.rest(i, Outcome::Failed)
    }

    /// Notes the end of a run that nothing of the thread continues.
    fn rest(&mut self, i: usize, outcome: Outcome) {
        let id = self.threads[i].id;
        if self.busy(id) {
            return;
        }
        self.threads[i].phase = Phase::Idle;
        self.prompts.held.remove(&id);
        if outcome == Outcome::Failed {
            self.news.push((id, News::Failed))
        }
        crate::cue::finish_cues(self, id, outcome)
    }

    fn close_workflow(&mut self, i: usize, halted: bool) {
        let id = self.threads[i].id;
        self.end_workflow(i);
        if halted {
            return self.rest(i, Outcome::Stopped);
        }
        if !self.send_next(i) {
            self.news.push((id, News::Finished))
        }
        crate::cue::finish_cues(self, id, Outcome::Done)
    }

    /// Lets the last part of a copy resolve its conflicts, once for each merge that finds new ones.
    fn clash(
        &mut self,
        i: usize,
        work: &Preparation,
        lane: usize,
        files: Vec<String>,
        mark: String,
    ) {
        let t = &self.threads[i];
        // The other parts that start from this copy wait for the end of the conflict too.
        let same = |w: &mut Preparation| {
            let merges = w.thread == t.id && w.step == Merge;
            merges && t.merge_for(w.part).sources.iter().any(|s| s.lane == lane)
        };
        let queued = self.preparations.extract_if(.., same);
        let queued: Vec<_> = queued.filter_map(|w| w.part).collect();
        let t = &mut self.threads[i];
        for p in queued.into_iter().chain(work.part) {
            t.score[p].status = PartStatus::Waiting;
            t.score[p].activity.clear()
        }
        let lanes = t.part_lanes();
        let inside = |&p: &usize| lanes[p] == Some(lane) && t.score[p].status == PartStatus::Done;
        let last = (0..lanes.len()).rev().find(inside);
        let (Some(p), Some(copy)) = (last, t.lanes.copies.get_mut(&lane)) else {
            return self.unprepared(
                i,
                work.part,
                mark!("The copies could not be merged.").into(),
            );
        };
        let conflict = copy.conflict.get_or_insert_default();
        if !mark.is_empty() {
            conflict.mark = mark;
            conflict.tried = false
        }
        conflict.files = files;
        let tried = std::mem::replace(&mut conflict.tried, !work.halted);
        let names = headline(&conflict.files.join(", "), 120);
        let mut prompt = conflict_prompt(&copy.folder, &conflict.files);
        let part = &mut t.score[p];
        if work.halted {
            part.status = PartStatus::Stopped;
            return self.rest(i, Outcome::Stopped);
        }
        if tried {
            part.status = PartStatus::Failed;
            part.activity = t!("Conflicts in {names}", names);
            return self.rest(i, Outcome::Failed);
        }
        part.status = PartStatus::Playing;
        part.activity = t!("Resolving {names}", names);
        let whole = format!(
            "You ran the step \"{}\" with this result:\n{}\n\n{prompt}",
            part.title, part.result
        );
        let mut fresh = String::new();
        if part.session.is_empty() {
            prompt = whole
        } else {
            fresh = whole
        }
        let job = part_job(self, i, p, prompt, fresh);
        self.jobs.push(job)
    }

    /// Ends the run in which part `p` resolved the conflicts of its copy.
    pub(super) fn resolved(&mut self, i: usize, p: usize) {
        hand_over(&mut self.threads[i].score, p);
        advance(self, i);
    }

    /// Lets a part try again to resolve the conflicts of its copy. Returns whether it has some.
    pub(super) fn retry_conflict(&mut self, i: usize, p: usize) -> bool {
        let t = &mut self.threads[i];
        let lane = t.part_lanes()[p];
        let copy = lane.and_then(|lane| t.lanes.copies.get_mut(&lane));
        let Some(conflict) = copy.and_then(|copy| copy.conflict.as_mut()) else {
            return false;
        };
        conflict.tried = false;
        t.score[p].status = PartStatus::Done;
        t.score[p].activity.clear();
        true
    }

    /// Stops the work on the copies of these threads. A merge that runs is not cut off.
    pub(crate) fn halt_preparations(&mut self, stops: &[u64]) {
        for work in std::mem::take(&mut self.preparations) {
            if !stops.contains(&work.thread) || work.step == Merging {
                let halted = work.halted || stops.contains(&work.thread);
                self.preparations.push(Preparation { halted, ..work });
                continue;
            }
            if let Some(i) = self.find(work.thread) {
                if let Some(p) = work.part {
                    self.threads[i].score[p].status = PartStatus::Stopped
                }
                self.saves.push(work.thread);
                self.rest(i, Outcome::Stopped)
            }
        }
    }
}
