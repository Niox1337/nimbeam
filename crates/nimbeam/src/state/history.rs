use super::*;
pub const UNREADABLE_FOLDER: &str = "Could not read the conversation folder.";
pub fn startup_notice(skipped: &UnreadThreads, private_failed: bool, config: &str) -> String {
    let mut notices = vec![];
    if skipped.folder {
        notices.push(UNREADABLE_FOLDER.into())
    } else if let [name] = &skipped.files[..] {
        notices.push(format!(
            "Could not read 1 conversation ({name}). The file was kept."
        ))
    } else if !skipped.files.is_empty() {
        notices.push(format!(
            "Could not read {} conversations. The files were kept.",
            skipped.files.len()
        ))
    }
    if private_failed {
        notices.push("Could not make the conversation folder private.".into())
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
    s.notice = "Could not read this conversation. The file was kept.".into();
    false
}
pub fn prepare_message(s: &mut State, dir: &str, msg: &Msg) -> bool {
    let id = match msg {
        Msg::Open(id) | Msg::Search(SearchMsg::Find(id, ..)) => *id,
        _ => return true,
    };
    let Some(i) = s.stage.find(id) else {
        return false;
    };
    if ensure_entries(s, dir, i) {
        return true;
    }
    s.timeline.close();
    false
}
pub fn release_entries(s: &mut State) {
    for i in 0..s.stage.threads.len() {
        let t = &s.stage.threads[i];
        let id = t.id;
        if t.away.is_some()
            || s.current == Some(id)
            || s.unsaved.contains(&id)
            || s.stage.saves.contains(&id)
            || s.stage.busy(id)
            || s.stage.question(id).is_some()
            || s.stage.waits.contains_key(&id)
            || s.stage.plans.contains_key(&id)
            || !t.queue.is_empty()
            || t.run.is_some()
            || t.phase != Phase::Idle
            || t.score.iter().any(|p| p.status == PartStatus::Playing)
            || s.git.thread == Some(id)
            || s.history.active.contains_key(&id)
            || s.guard.play == Some(id)
            || s.guard.checks.contains_key(&id)
            || s.inbox.undo.is_some_and(|u| u.id == id)
        {
            continue;
        }
        s.stage.threads[i].drop_entries()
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
    let saves = take(&mut s.stage.saves);
    for &id in &saves {
        let Some(i) = s.stage.find(id) else { continue };
        let t = &mut s.stage.threads[i];
        if save_thread(dir, t, &mut s.unsaved).is_err() {
            let error = format!("This thread could not be saved to {dir}/{id}.json.");
            if t.read_entries(dir).is_err() {
                s.notice = error
            } else {
                t.push(EntryKind::Fault, s.setup.conductor, error)
            }
        }
    }
    for t in take(&mut s.stage.archives) {
        let id = t.id;
        let saved = !saves.contains(&id) && !s.unsaved.contains(&id)
            || save_thread(dir, &t, &mut s.unsaved).is_ok();
        if saved && archive(dir, id).is_ok() {
            s.unread.remove(&id);
            s.inbox.offer(Undo {
                id,
                action: PutAway::Archived,
                before: Inbox::default(),
            });
            s.inbox.archived = Some(t)
        } else {
            s.notice = format!("\"{}\" could not be archived.", t.title);
            s.stage.restore(t)
        }
    }
    release_entries(s)
}
pub fn working_in_background(s: &State) -> bool {
    s.guard.play.is_some()
        || !s.stage.live.is_empty()
        || !s.stage.jobs.is_empty()
        || s.stage.threads.iter().any(|t| !t.cues.is_empty())
        || s.git.first.as_ref().is_some_and(|f| f.cue.is_some())
}
