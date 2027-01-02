use super::*;
pub const UNREADABLE_FOLDER: &str = mark!("Could not read the conversation folder.");
pub fn startup_notice(skipped: &UnreadThreads, private_failed: bool, config: &str) -> String {
    let mut notices = vec![];
    if skipped.folder {
        notices.push(tr(UNREADABLE_FOLDER).into())
    } else if let [name] = &skipped.files[..] {
        notices.push(t!(
            "Could not read 1 conversation ({name}). The file was kept.",
            name
        ))
    } else if !skipped.files.is_empty() {
        notices.push(t!(
            "Could not read {n} conversations. The files were kept.",
            n = skipped.files.len()
        ))
    }
    if private_failed {
        notices.push(t!("Could not make the conversation folder private.").into())
    }
    if !config.is_empty() {
        notices.push(config.into())
    }
    notices.join("\n")
}
pub fn ensure_entries(s: &mut State, dir: &str, i: usize) -> bool {
    if s.stage
        .threads
        .get_mut(i)
        .is_some_and(|t| t.read_entries(dir).is_ok())
    {
        return true;
    }
    s.notice = t!("Could not read this conversation. The file was kept.").into();
    false
}
impl Composer {
    pub(crate) fn prepend_prompt(&mut self, mut prompt: Prompt) {
        if !prompt.text.is_empty() {
            if !self.field.is_empty() {
                prompt.text.push('\n');
                prompt.text.push_str(&self.field)
            }
            self.show(prompt.text)
        }
        self.add_files(prompt.files)
    }
}

pub(crate) fn replay_prompt(s: &mut State, msg: Msg, prompt: Prompt) {
    let before = s.current;
    let mut next = take(&mut s.composer);
    s.composer.drafts = take(&mut next.drafts);
    s.composer.show(prompt.text);
    s.composer.files = prompt.files;
    s.update(msg);
    if !next.has_prompt() {
        return;
    }
    if let Some(id) = before.filter(|_| s.current != before) {
        s.composer.drafts.edit(id, |d| d.prompt = next.prompt())
    } else {
        next.drafts = take(&mut s.composer.drafts);
        if s.composer.has_prompt() {
            next.prepend_prompt(s.composer.prompt())
        }
        s.composer = next
    }
}

pub(crate) fn message_history(s: &State, msg: &Msg) -> Option<u64> {
    match msg {
        Msg::Send
        | Msg::Compose(Writing::History(_))
        | Msg::Meter(MeterMsg::Continue | MeterMsg::Compact)
        | Msg::Prompt(PromptMsg::Background)
        | Msg::Side(SideMsg::Ask(_))
        | Msg::Read(Read::LastReply | Read::Retry)
        | Msg::Timeline(TimelineMsg::Prompts)
        | Msg::Play
        | Msg::Continue { .. } => s.current,
        Msg::Open(id)
        | Msg::Fork(id, _)
        | Msg::ForkApart(id)
        | Msg::Search(SearchMsg::Find(id, ..)) => Some(*id),
        _ => None,
    }
}
pub fn prepare_message(s: &mut State, dir: &str, msg: &Msg) -> bool {
    let Some(id) = message_history(s, msg) else {
        return true;
    };
    let Some(i) = s.stage.find(id) else {
        return false;
    };
    if ensure_entries(s, dir, i) {
        return true;
    }
    s.timeline.close();
    s.tabs.menu = None;
    false
}
/// The bytes of tool calls that stay for threads that are closed.
const KEPT_CALLS: usize = 8 << 20;
pub fn release_entries(s: &mut State, dir: &str) {
    let mut released = false;
    for i in 0..s.stage.threads.len() {
        let t = &s.stage.threads[i];
        let id = t.id;
        if t.away.is_some()
            || s.current == Some(id)
            || s.phones.watched.contains(&id)
            || s.unsaved.contains(&id)
            || s.stage.saves.contains(&id)
            || s.stage.unjudged.contains(&id)
            || saving(dir, id)
            || s.stage.busy(id)
            || s.stage.question(id).is_some()
            || s.stage.waits.contains_key(&id)
            || s.stage.plans.contains_key(&id)
            || !t.queue.is_empty()
            || !matches!(t.run, None | Some(RunMark::Turn(Phase::Idle)))
            || t.phase != Phase::Idle
            || t.score.iter().any(|p| p.status == PartStatus::Playing)
            || s.git.thread == Some(id)
            || s.history.active.contains_key(&id)
            || s.guard.play == Some(id)
            || s.cue.limited.iter().any(|l| l.0 == id)
            || s.guard.checks.contains_key(&id)
            || s.inbox.undo.is_some_and(|u| u.id == id)
            || s.side_open(id)
        {
            continue;
        }
        s.stage.threads[i].drop_entries();
        released = true
    }
    if !released {
        return;
    }
    crate::memory::give_back_memory();
    let mut size: usize = s.stage.tools.values().map(ToolLog::size).sum();
    for t in s.stage.threads.iter().rev().filter(|t| t.away.is_some()) {
        if size <= KEPT_CALLS {
            break;
        }
        size -= s.stage.tools.remove(&t.id).map_or(0, |log| log.size())
    }
}
pub fn save_thread(dir: &str, t: &Thread, unsaved: &mut HashSet<u64>) -> io::Result<()> {
    let result = save(dir, t);
    if result.is_ok() {
        unsaved.remove(&t.id);
    } else {
        unsaved.insert(t.id);
    }
    result
}
/// How long new output of a running thread, or a thread that could not be saved, waits.
pub const KEEP_NS: u64 = 30_000_000_000;
/// Saves the output of running threads and what could not be saved before, one thread in a pass.
pub fn keep_running(s: &mut State, dir: &str, now: u64) {
    let (stage, unsaved) = (&s.stage, &mut s.unsaved);
    unsaved.retain(|&id| stage.find(id).is_some());
    let heard = &stage.heard_ns;
    s.kept_ns
        .retain(|id, _| heard.contains_key(id) || unsaved.contains(id));
    for &id in heard.keys().chain(&*unsaved) {
        s.kept_ns.entry(id).or_insert(now);
    }
    let due = |(id, &at): (&u64, &u64)| {
        let new = unsaved.contains(id) || heard.get(id).is_some_and(|&heard| heard > at);
        (new && now >= at + KEEP_NS).then_some(*id)
    };
    let Some(id) = s.kept_ns.iter().find_map(due) else {
        return;
    };
    s.kept_ns.insert(id, now);
    if let Some(i) = s.stage.find(id) {
        // The save at the end of the run reports a problem.
        save_later(dir, &s.stage.threads[i], false)
    }
}
/// Notes how the saves of threads ended.
fn saves_ended(s: &mut State, dir: &str) {
    s.stage.hear_saves(dir);
    for Saved { id, ok, report } in take(&mut s.stage.saved) {
        if ok {
            s.unsaved.remove(&id);
            continue;
        }
        s.unsaved.insert(id);
        let Some(i) = s.stage.find(id).filter(|_| report) else {
            continue;
        };
        let t = &mut s.stage.threads[i];
        let error = t!(
            "This thread could not be saved to {path}.",
            path = format!("{dir}/{id}.json")
        );
        if t.read_entries(dir).is_err() {
            s.notice = error
        } else {
            t.push(EntryKind::Fault, s.setup.conductor, error)
        }
    }
}
/// Saves every thread with something new and waits for the drive. False when one of them could not
/// be saved.
pub fn save_all(s: &mut State, dir: &str) -> bool {
    finish_saves(dir, None);
    saves_ended(s, dir);
    let running = s.stage.heard_ns.keys();
    let ids: HashSet<u64> = running
        .chain(&s.stage.saves)
        .chain(&s.unsaved)
        .copied()
        .collect();
    let mut all = true;
    for id in ids {
        if let Some(i) = s.stage.find(id) {
            all &= save_thread(dir, &s.stage.threads[i], &mut s.unsaved).is_ok()
        }
    }
    all
}
pub fn keep(s: &mut State, dir: &str) {
    if !s.stage.plan_results.is_empty() {
        plan_results(s)
    }
    if !s.stage.command_lists.is_empty() {
        keep_commands(s, dir)
    }
    if !s.stage.offers.is_empty() {
        keep_models(s, dir)
    }
    saves_ended(s, dir);
    let mut saves = take(&mut s.stage.saves);
    saves.sort_unstable();
    saves.dedup();
    for &id in &saves {
        if let Some(i) = s.stage.find(id) {
            save_later(dir, &s.stage.threads[i], true)
        }
    }
    for mut t in take(&mut s.stage.archives) {
        let id = t.id;
        let saved = !saves.contains(&id) && !s.unsaved.contains(&id) && !saving(dir, id)
            || save_thread(dir, &t, &mut s.unsaved).is_ok();
        if saved && archive(dir, id).is_ok() {
            s.unread.remove(&id);
            s.inbox.offer(Undo {
                id,
                action: PutAway::Archived,
                before: Inbox::default(),
            });
            t.drop_entries();
            s.inbox.archived = Some(t)
        } else {
            s.notice = t!("\"{title}\" could not be archived.", title = t.title);
            s.stage.restore(t)
        }
    }
    release_entries(s, dir)
}
pub fn agents_work(s: &State) -> bool {
    let g = &s.stage;
    !g.live.is_empty() || !g.jobs.is_empty() || !g.preparations.is_empty()
}
pub fn working_in_background(s: &State) -> bool {
    s.guard.play.is_some()
        || agents_work(s)
        || s.stage.threads.iter().any(|t| !t.cues.is_empty())
        || !s.cue.limited.is_empty()
        || s.git.first.as_ref().is_some_and(|f| f.cue.is_some())
        || s.project
            .copies
            .iter()
            .any(|c| s.project.preparing(c.thread))
}
