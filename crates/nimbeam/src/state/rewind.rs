use super::*;
use std::path::Path;
pub enum RewindMsg {
    Open(usize),
    Both(usize),
    Conversation(usize),
    Files(usize),
}
/// A prompt that leaves its thread with everything after it.
pub struct Cut {
    pub thread: u64,
    pub entry: usize,
    /// The last entry tells of the restored files and stays.
    pub restored: bool,
    pub ready: bool,
}
/// The text and the files a prompt was sent with, as far as the files still exist on this computer.
fn prompt_of(folder: &str, mut text: &str) -> Prompt {
    let mut files = VecDeque::new();
    while !text.is_empty() && !nimbeam_core::is_remote(folder) {
        let (rest, last) = text.rsplit_once('\n').unwrap_or(("", text));
        if !Path::new(last).is_absolute() || !Path::new(last).exists() {
            break;
        }
        files.push_front(last.to_owned());
        text = rest
    }
    Prompt {
        text: text.into(),
        files: files.into(),
        from: None,
    }
}
fn write_again(s: &mut State, prompt: Prompt) {
    s.composer.show(prompt.text);
    s.composer.files = prompt.files;
    s.composer.drafts.dirty = true;
    s.focus(Focus::Composer)
}
/// Copies a whole thread and its folder, so that both can go on at the same time.
pub fn fork_apart(s: &mut State, id: u64) {
    let Some(i) = s.stage.find(id) else { return };
    if s.git.busy() {
        s.notice = t!("Wait for the folder to be ready.").into();
        return;
    }
    let Some(new) = s.next_thread_id() else {
        return;
    };
    let mode = s.settings.mode_for(s.stage.threads[i].home());
    let Some(mut next) = s
        .stage
        .fork(i, None, new, mode)
        .filter(|t| !t.entries.is_empty())
    else {
        s.notice = t!("There is no finished reply to fork from yet.").into();
        return;
    };
    // A session goes on in the folder in which it began.
    next.fork = None;
    s.notice.clear();
    s.git.pending = Some(GitWork::Fork(copy_name(&next.title)));
    s.git.fork = Some((Box::new(next), s.current))
}
pub fn fork_thread(s: &mut State, i: usize, entry: Option<usize>, mode: Mode) {
    let t = &s.stage.threads[i];
    let mut end = None;
    let mut prompt = None;
    if let Some(e) = entry {
        match t.entries.get(e) {
            Some(item) if item.kind == EntryKind::Prompt => {
                prompt = Some(prompt_of(&t.folder, &item.text));
                end = Some(e)
            }
            Some(item) if item.kind == EntryKind::Reply && !item.open => end = Some(e + 1),
            _ => return,
        }
    }
    if end == Some(0) {
        let setup = Setup { mode, ..t.setup() };
        if s.has_draft(&setup.folder) {
            s.notice = t!("The new thread in this folder already has a prompt.").into();
            return;
        }
        s.page.launch = Some(setup.folder.clone());
        s.update(Msg::New);
        s.setup = setup
    } else {
        let Some(new) = s.next_thread_id() else {
            return;
        };
        let Some(next) = s
            .stage
            .fork(i, end, new, mode)
            .filter(|t| !t.entries.is_empty())
        else {
            s.notice = t!("There is no finished reply to fork from yet.").into();
            return;
        };
        s.stage.restore(next);
        s.stage.saves.push(new);
        s.update(Msg::Open(new))
    }
    if let Some(prompt) = prompt {
        write_again(s, prompt)
    }
}
/// Whether the conversation can lose its last prompts. The reason is shown if not.
fn can_cut(s: &mut State) -> bool {
    if s.composer.has_prompt() || s.sending.revision.is_some() {
        s.notice = t!("Clear the prompt before rewinding the conversation.").into();
        return false;
    }
    true
}
pub fn update_rewind(s: &mut State, msg: RewindMsg) {
    let Some(i) = s.at() else { return };
    let t = &s.stage.threads[i];
    let thread = t.id;
    if s.stage.busy(thread) {
        s.history.menu = None;
        s.notice = t!("Wait for the agent to finish before rewinding.").into();
        return;
    }
    let cut = |entry, ready| Cut {
        thread,
        entry,
        restored: false,
        ready,
    };
    match msg {
        RewindMsg::Open(e) => {
            s.history.menu = (s.history.menu != Some(e)).then_some(e);
            s.focus(Focus::Menu("rewind"))
        }
        RewindMsg::Files(e) => ask_restore(s, i, e),
        RewindMsg::Conversation(e) => {
            if can_cut(s) {
                s.history.cut = Some(cut(e, true))
            }
        }
        RewindMsg::Both(e) => {
            if can_cut(s) {
                ask_restore(s, i, e);
                s.history.cut = s.history.asking.then(|| cut(e, false))
            }
        }
    }
}
/// Cuts the open conversation once all of it is in the archive.
pub fn rewind_work(s: &mut State, dir: &str) {
    let Some(cut) = s.history.cut.take_if(|cut| cut.ready) else {
        return;
    };
    let Some(i) = s.at().filter(|_| s.current == Some(cut.thread)) else {
        return;
    };
    let files = |s: &mut State| {
        if cut.restored {
            s.notice = format!("{} {}", t!("The files are restored."), s.notice)
        }
    };
    if !can_cut(s) {
        return files(s);
    }
    let Some(entry) = s.stage.threads[i].entries.get(cut.entry) else {
        return;
    };
    let prompt = prompt_of(&s.stage.threads[i].folder, &entry.text);
    let before = s.stage.threads[i].entries.len();
    let Some(copy) = s.next_thread_id() else {
        return;
    };
    if s.stage
        .rewind(dir, i, cut.entry, cut.restored, copy, &local_time(copy))
        .is_err()
    {
        s.notice =
            t!("The conversation could not be saved in the archive and stays as it is.").into();
        return files(s);
    }
    let (id, end) = (cut.thread, cut.entry);
    s.unsaved.remove(&id);
    for e in end..before {
        for group in [false, true] {
            s.activity
                .open
                .remove(&crate::view::feed::fold_id(id, e, group));
        }
    }
    s.timeline.places.remove(&id);
    s.timeline.restore = None;
    s.reading = Reading {
        refresh: true,
        pending: s.reading.pending,
        ..Default::default()
    };
    s.pick = Pick::default();
    s.open_part = None;
    keep_comment(s);
    s.review.close();
    s.history.cuts += 1;
    s.to_end = true;
    write_again(s, prompt);
    s.notice = t!("The full conversation is in Settings, Archive.").into()
}
