//! What agents do in Nimbeam itself, and what the user has to allow first.

use super::{
    Notify,
    phones::{Submission, folders, workflows},
};
use crate::{
    Destination, Msg, State, add_cue, ensure_entries, folded_text, match_at, project_name,
    scan_entries, view::menus::mode_label, viewable, web,
};
use nimbeam_core::{
    AppAction, Ask, Cue, Member, Mode, NewThread, News, Prompt, Seat, ServiceCall, Setup, Thread,
    Trigger, bundle, host_of, is_remote, local_file, media, remote_folder, shown_folder,
};
use nimbeam_link::Outcome;
use nimbeam_locale::t;
use std::sync::Arc;

/// How many threads a list shows, and how many bytes of a thread are read.
const SHOWN: usize = 40;
const READ: usize = 24 << 10;

/// The thread an agent of the thread `own` means.
fn place(s: &State, own: u64, id: u64) -> Result<usize, String> {
    s.stage
        .find(id)
        .filter(|&i| reaches(s, own, &s.stage.threads[i]))
        .ok_or_else(|| format!("There is no thread {id}."))
}

/// Whether agents of the thread `own` know of another one. Those on a host only know its threads.
fn reaches(s: &State, own: u64, t: &Thread) -> bool {
    let Some(own) = s.stage.find(own) else {
        return false;
    };
    let host = host_of(s.stage.threads[own].home());
    host.is_none() || host == host_of(t.home())
}

/// What the user has to allow before an action, if anything.
pub(super) fn approval(
    s: &State,
    seat: Seat,
    mode: Mode,
    action: &AppAction,
) -> Result<Option<Ask>, String> {
    let own = &s.stage.threads[place(s, seat.thread, seat.thread)?];
    let ask = |tool: &str, detail: String, mode: Mode| Ask {
        tool: tool.into(),
        detail,
        lasting: mode == Mode::Bypass,
        ..Ask::default()
    };
    Ok(match action {
        AppAction::List {
            everywhere: true, ..
        } => {
            let agent = seat.agent.label();
            let detail = t!("{agent} sees the threads of all projects.", agent);
            Some(ask(t!("List all threads"), detail, Mode::Ask))
        }
        AppAction::Read(id) => {
            let t = &s.stage.threads[place(s, seat.thread, *id)?];
            let detail = format!("{}\n{}", t.title, shown_folder(t.home()));
            (t.home() != own.home()).then(|| ask(t!("Read thread"), detail, Mode::Ask))
        }
        AppAction::New(new) => {
            let setup = plan(s, own, mode, new)?;
            let report = if new.report {
                format!("\n{}", t!("When it is done, this thread goes on."))
            } else {
                String::new()
            };
            let detail = format!("{}{report}\n\n{}", about(s, &setup), new.prompt);
            Some(ask(t!("New thread"), detail, setup.mode))
        }
        AppAction::Send(id, _) if *id == seat.thread => {
            return Err("This is your own thread.".into());
        }
        AppAction::Send(id, prompt) => {
            let i = place(s, seat.thread, *id)?;
            let setup = s.phone_setup(i);
            let title = &s.stage.threads[i].title;
            let detail = format!(
                "{}\n{}\n\n{prompt}",
                t!("To {title}", title),
                about(s, &setup)
            );
            Some(ask(t!("Send to thread"), detail, setup.mode))
        }
        AppAction::Wake(..) if seat.part.is_some() => {
            return Err("A part of a score has no later turn.".into());
        }
        _ => None,
    })
}

/// Who runs a prompt, how and where, in words.
fn about(s: &State, setup: &Setup) -> String {
    let mode = setup.mode.allowed(s.stage.allow_bypass);
    let run = if setup.orchestra {
        t!("Orchestra")
    } else {
        &setup.workflow
    };
    let words = [
        s.settings.label(setup.lead()),
        &setup.model,
        crate::view::menus::effort_label(&setup.effort),
        mode_label(mode, setup.conductor.auto_edit()),
        run,
    ];
    let words: Vec<_> = words.into_iter().filter(|w| !w.is_empty()).collect();
    format!("{}\n{}", words.join(", "), shown_folder(&setup.folder))
}

/// The setup of a new thread, which has the permissions of the run that asks for it.
fn plan(s: &State, own: &Thread, mode: Mode, new: &NewThread) -> Result<Setup, String> {
    let mut setup = Setup {
        folder: own.home().into(),
        mode,
        orchestra: false,
        ..own.setup()
    };
    if !new.folder.is_empty() {
        let folder = match host_of(own.home()) {
            Some(host) => remote_folder(&host, &new.folder),
            None => new.folder.clone(),
        };
        if !folders(s).any(|f| f == folder) {
            return Err(format!("{} is not a project of the user.", new.folder));
        }
        setup.folder = folder
    }
    let pin = s.stage.pins.get(&setup.folder);
    if let Some(agent) = new.agent.filter(|&a| a != setup.conductor) {
        let own = pin.filter(|m| m.agent == agent).map(|m| m.account);
        let account = own.or_else(|| s.stage.account_of(agent, 0));
        let account = account.ok_or_else(|| format!("{} is not in use.", agent.label()))?;
        if !s.stage.reaches(agent, &setup.folder) {
            return Err(format!(
                "{} is not on the computer of this project.",
                agent.label()
            ));
        }
        let choice = s.stage.default_choice(agent);
        setup.choose(Member { agent, account });
        (setup.model, setup.effort) = (choice.model, choice.effort)
    }
    if let Some(m) = pin.filter(|m| m.agent == setup.conductor) {
        setup.account = m.account
    }
    if !s.stage.available.contains(&setup.lead()) && s.settings.pinned(&setup.folder, setup.lead())
    {
        return Err("The account of this project is not available.".into());
    }
    let offer = s.stage.offers.iter().find(|o| o.agent == setup.conductor);
    if !new.model.is_empty() {
        if offer.is_some_and(|o| !o.names.is_empty() && !o.names.iter().any(|m| m.id == new.model))
        {
            return Err(format!(
                "There is no model {}. The settings topic choices lists them.",
                new.model
            ));
        }
        setup.model.clone_from(&new.model);
        setup.effort.clear()
    }
    if !new.effort.is_empty() {
        let mut efforts = offer
            .into_iter()
            .flat_map(|o| {
                let levels = o.names.iter().flat_map(|m| &m.levels);
                o.efforts.iter().map(|e| &e.id).chain(levels)
            })
            .peekable();
        if efforts.peek().is_some() && !efforts.any(|e| *e == new.effort) {
            return Err(format!("There is no effort {}.", new.effort));
        }
        setup.effort.clone_from(&new.effort)
    }
    if new.run.eq_ignore_ascii_case("orchestra") {
        setup.orchestra = true
    } else if !new.run.is_empty() {
        let name = workflows(s).find(|name| *name == new.run);
        setup.workflow = name
            .ok_or_else(|| format!("There is no workflow {}.", new.run))?
            .into()
    }
    Ok(setup)
}

/// Does what is allowed and answers the agent.
pub(super) fn run(
    s: &mut State,
    dir: &str,
    notify: &Notify,
    from: (Seat, Mode),
    action: AppAction,
    call: ServiceCall,
) {
    if let AppAction::List { query, everywhere } = action {
        return list(s, dir, from.0, query, everywhere, call);
    }
    match act(s, dir, from, action) {
        Ok(text) => call.reply(&text, false),
        Err(why) => call.reply(&why, true),
    }
    notify()
}

fn act(
    s: &mut State,
    dir: &str,
    (seat, mode): (Seat, Mode),
    action: AppAction,
) -> Result<String, String> {
    let unread = || "The thread could not be read.".to_owned();
    match action {
        AppAction::List { .. } => unreachable!(),
        AppAction::Read(id) => {
            let i = place(s, seat.thread, id)?;
            if !ensure_entries(s, dir, i) {
                return Err(unread());
            }
            let t = &s.stage.threads[i];
            Ok(format!("{}\n\n{}", row(s, t, true), t.excerpt(READ)))
        }
        AppAction::New(new) => {
            let own = &s.stage.threads[place(s, seat.thread, seat.thread)?];
            let setup = plan(s, own, mode, &new)?;
            let report = new.report;
            let id = submit(s, dir, seat.thread, None, setup, new.prompt)?.unwrap_or_default();
            if !s.stage.busy(id) {
                return Err(format!(
                    "Thread {id} was created, but its workflow could not start."
                ));
            }
            let told = match report {
                false => "",
                true if await_end(s, dir, seat.thread, id) => " You get a turn when it is done.",
                true => " You will not hear when it is done.",
            };
            Ok(format!("Thread {id} has started.{told}"))
        }
        AppAction::Send(id, prompt) => {
            let i = place(s, seat.thread, id)?;
            let busy = s.stage.busy(id);
            let setup = s.phone_setup(i);
            submit(s, dir, seat.thread, Some(id), setup, prompt)?;
            Ok(if busy {
                "The prompt waits until the thread has finished its turn."
            } else {
                "The prompt was sent."
            }
            .into())
        }
        AppAction::Wake(minutes, text) => {
            let i = place(s, seat.thread, seat.thread)?;
            let t = &mut s.stage.threads[i];
            let before = t.cues.clone();
            t.cues.retain(|c| c.prompt.from != Some(seat.thread));
            let cue = Cue {
                prompt: Prompt {
                    text,
                    from: Some(seat.thread),
                    ..Prompt::default()
                },
                setup: t.setup(),
                trigger: Trigger::Instant(s.now_ms + minutes * 60_000),
                ..Cue::default()
            };
            if !add_cue(s, dir, i, cue) {
                s.stage.threads[i].cues = before;
                return Err("The time could not be saved.".into());
            }
            Ok(format!("You get a turn in {minutes} min. End this one."))
        }
        shown => {
            if s.file.open() || s.in_settings || s.current != Some(seat.thread) {
                return Err("Nothing was shown. The user is looking at something else.".into());
            }
            show(s, dir, seat.thread, shown)
        }
    }
}

/// Changes what the user sees, who looks at `own` now.
fn show(s: &mut State, dir: &str, own: u64, action: AppAction) -> Result<String, String> {
    match action {
        AppAction::Open(id) => {
            let i = place(s, own, id)?;
            if ensure_entries(s, dir, i) {
                s.update(Msg::Open(id))
            }
            if s.current != Some(id) {
                return Err("The thread could not be opened.".into());
            }
            Ok("The thread is open.".into())
        }
        AppAction::Fork(id) => {
            let id = id.unwrap_or(own);
            let i = place(s, own, id)?;
            if ensure_entries(s, dir, i) {
                crate::fork_thread(s, i, None, s.stage.threads[i].mode)
            }
            match s.current.filter(|&now| now != own) {
                Some(new) => Ok(format!("The copy is open as thread {new}.")),
                None => Err("There is no finished reply to fork from yet.".into()),
            }
        }
        AppAction::File(path) => {
            let folder = &s.stage.threads[place(s, own, own)?].folder;
            // A folder on a host is only read when the file opens.
            let file = if is_remote(folder) {
                Some(path.clone()).filter(|path| !web(path))
            } else {
                local_file(folder, &path)
            };
            let file = file.ok_or_else(|| format!("There is no file {path} in this project."))?;
            if viewable(&file) || bundle(&file) || media(&path).is_some() {
                return Err("Only text can be shown. Link this file in your reply.".into());
            }
            s.reading.open = Some(Destination::Link(path));
            Ok("The file opens.".into())
        }
        AppAction::Changes => {
            if !s.review.open {
                s.update(Msg::Changes)
            }
            if !s.review.open {
                return Err("The changes could not be shown.".into());
            }
            Ok("The changes are shown.".into())
        }
        _ => {
            if !s.terminals.contains(&own) {
                let focus = s.focus.clone();
                s.update(Msg::Terminal);
                s.focus = focus
            }
            Ok("The terminal is shown.".into())
        }
    }
}

/// Gives the thread `own` a turn once the thread `id` is done.
fn await_end(s: &mut State, dir: &str, own: u64, id: u64) -> bool {
    let (Some(i), Some(k)) = (s.stage.find(own), s.stage.find(id)) else {
        return false;
    };
    let cue = Cue {
        prompt: Prompt {
            text: format!("Thread {id} is done. Read it and go on."),
            from: Some(id),
            ..Prompt::default()
        },
        setup: s.stage.threads[i].setup(),
        trigger: Trigger::After(id),
        title: s.stage.threads[k].title.clone(),
        ..Cue::default()
    };
    add_cue(s, dir, i, cue)
}

fn submit(
    s: &mut State,
    dir: &str,
    from: u64,
    thread: Option<u64>,
    setup: Setup,
    text: String,
) -> Result<Option<u64>, String> {
    let task = Submission {
        thread,
        setup,
        prompt: Prompt {
            text,
            files: vec![],
            from: Some(from),
        },
        copy: None,
    };
    let live = Arc::new(());
    let ready = task.prepare(dir.into(), vec![], false, None, Arc::downgrade(&live));
    let sent = ready.and_then(|task| task.ok_or(Outcome::Gone)?.submit(s, dir));
    sent.map_err(|outcome| match outcome {
        Outcome::Refused(why) => why,
        _ => "Nothing was sent. The thread has changed.".into(),
    })
}

/// A thread in one line.
fn row(s: &State, t: &Thread, everywhere: bool) -> String {
    let status = if s.stage.question(t.id).is_some() {
        "waits for the user"
    } else if s.stage.busy(t.id) {
        "works"
    } else if s.unread.get(&t.id) == Some(&News::Failed) {
        "failed"
    } else {
        "idle"
    };
    let mut line = format!("{} {} ({}, {status}", t.id, t.title, t.conductor.label());
    if everywhere {
        line.push_str(", ");
        line.push_str(t.home())
    }
    line + ")"
}

/// Lists threads, the newest first. Text is searched on a thread of its own.
fn list(s: &State, dir: &str, seat: Seat, query: String, everywhere: bool, call: ServiceCall) {
    let home = s.stage.find(seat.thread);
    let home = home.map_or("", |i| s.stage.threads[i].home());
    let threads = s.stage.threads.iter();
    let threads = threads.filter(|t| {
        t.id != seat.thread && (everywhere && reaches(s, seat.thread, t) || t.home() == home)
    });
    let answer = |rows: Vec<String>, call: ServiceCall| {
        let text = match rows.len() {
            0 => "No threads.".into(),
            SHOWN => format!("{}\nThere may be more.", rows.join("\n")),
            _ => rows.join("\n"),
        };
        call.reply(&text, false)
    };
    if query.is_empty() {
        let rows = threads.take(SHOWN).map(|t| row(s, t, everywhere));
        return answer(rows.collect(), call);
    }
    let threads: Vec<_> = threads
        .map(|t| {
            let project = project_name(&s.settings, t.home()).into_owned();
            (t.clone(), project, row(s, t, everywhere))
        })
        .collect();
    let (dir, query) = (dir.to_owned(), folded_text(&query));
    let _ = std::thread::Builder::new().spawn(move || {
        let mut rows = vec![];
        for (mut t, project, row) in threads {
            if call.gone() || rows.len() == SHOWN {
                break;
            }
            if match_at(&t.title, &query).is_some() {
                rows.push(row)
            } else if t.read_entries(&dir).is_ok()
                && let Some(hit) = scan_entries(&t, &project, &query, || call.gone()).next()
            {
                rows.push(format!("{row}\n  {}", hit.excerpt.trim()))
            }
        }
        answer(rows, call)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::test_helper::{sample, seat};
    use nimbeam_core::Agent;

    fn new(folder: &str) -> AppAction {
        AppAction::New(Box::new(NewThread {
            prompt: "Fix it".into(),
            folder: folder.into(),
            ..NewThread::default()
        }))
    }

    fn with_other() -> State {
        let mut s = sample();
        s.now_ms = 42;
        let mut t = Thread::new(8, "Other", s.setup.clone());
        t.folder = "/elsewhere".into();
        t.mode = Mode::Bypass;
        s.settings.prefs.allow_bypass = true;
        s.settings.prefs.mode = Mode::Bypass;
        s.stage.allow_bypass = true;
        s.stage.restore(t);
        s
    }

    #[test]
    fn a_new_thread_asks_first_and_gets_no_more_than_the_run() {
        let mut s = with_other();
        s.stage.threads.iter_mut().for_each(|t| t.mode = Mode::Auto);
        for mode in [Mode::ReadOnly, Mode::Bypass] {
            let ask = approval(&s, seat(7), mode, &new("")).unwrap().unwrap();
            assert_eq!(ask.lasting, mode == Mode::Bypass);
            assert!(
                ask.detail.contains(mode_label(mode, false)),
                "{}",
                ask.detail
            );
        }
        assert!(approval(&s, seat(7), Mode::Ask, &new("/unknown")).is_err());
        let own = &s.stage.threads[s.stage.find(7).unwrap()];
        let request = NewThread {
            run: "Orchestra".into(),
            ..NewThread::default()
        };
        let setup = plan(&s, own, Mode::ReadOnly, &request).unwrap();
        assert!(setup.mode == Mode::ReadOnly && setup.orchestra);
    }

    #[test]
    fn other_projects_and_other_threads_need_the_user() {
        let s = with_other();
        let ask = |action| approval(&s, seat(7), Mode::Bypass, &action).unwrap();
        let list = |everywhere| AppAction::List {
            query: String::new(),
            everywhere,
        };
        assert!(ask(list(false)).is_none() && ask(list(true)).is_some());
        assert!(ask(AppAction::Read(7)).is_none() && ask(AppAction::Read(8)).is_some());
        let send = ask(AppAction::Send(8, "Go on".into())).unwrap();
        assert!(send.lasting && send.detail.contains("Other"));
        let own = AppAction::Send(7, "Go on".into());
        assert!(approval(&s, seat(7), Mode::Bypass, &own).is_err());
    }

    #[test]
    fn an_agent_on_a_host_only_knows_the_threads_there() {
        let mut s = with_other();
        let far = |host, path| remote_folder(&nimbeam_core::ssh_target(host).unwrap(), path);
        let mut near = Thread::new(9, "Near", s.setup.clone());
        near.folder = far("me@far", "/srv/other");
        s.stage.restore(near);
        let own = s.stage.find(7).unwrap();
        s.stage.threads[own].folder = far("me@far", "/srv/app");
        s.settings.projects.push(nimbeam_core::Project {
            folder: "/elsewhere".into(),
            ..Default::default()
        });
        let ask = |action| approval(&s, seat(7), Mode::Ask, &action);
        assert!(ask(AppAction::Read(8)).is_err() && ask(AppAction::Read(9)).is_ok());
        assert!(ask(AppAction::Send(8, "Go".into())).is_err());
        assert!(ask(new("/elsewhere")).is_err() && ask(new("/srv/other")).is_ok());
        assert!(act(&mut s, "", (seat(7), Mode::Ask), AppAction::Open(8)).is_err());
        let known = |id| reaches(&s, 7, &s.stage.threads[s.stage.find(id).unwrap()]);
        assert!(!known(8) && known(9));
    }

    #[test]
    fn an_agent_moves_the_view_only_for_the_thread_the_user_looks_at() {
        let mut s = with_other();
        let from = |thread| (seat(thread), Mode::Ask);
        assert!(act(&mut s, "", from(8), AppAction::Terminal).is_err());
        assert!(s.terminals.is_empty());
        assert!(act(&mut s, "", from(7), AppAction::Terminal).is_ok());
        assert!(act(&mut s, "", from(7), AppAction::Terminal).is_ok());
        assert!(s.terminals.contains(&7));
        assert!(act(&mut s, "", from(7), AppAction::Changes).is_ok());
        assert!(act(&mut s, "", from(7), AppAction::Fork(None)).is_ok());
        assert_eq!(s.current, Some(42));
        let i = s.stage.find(42).unwrap();
        assert_eq!(s.stage.threads[i].mode, Mode::Ask);
        assert_eq!(s.stage.threads[i].conductor, Agent::Claude);
        assert!(act(&mut s, "", from(7), AppAction::Open(8)).is_err());
        assert!(act(&mut s, "", from(42), AppAction::Open(8)).is_ok());
        assert_eq!(s.current, Some(8));
    }

    #[test]
    fn a_thread_an_agent_starts_leaves_the_open_one_alone() {
        let mut s = with_other();
        let dir = crate::state::test_helper::TempDir::new().unwrap();
        s.setup.folder = dir.0.clone();
        s.stage
            .threads
            .iter_mut()
            .for_each(|t| t.folder = dir.0.clone());
        s.composer.show("Still writing");
        let request = AppAction::New(Box::new(NewThread {
            prompt: "Fix it".into(),
            report: true,
            ..NewThread::default()
        }));
        let told = act(&mut s, &dir.0, (seat(7), Mode::ReadOnly), request).unwrap();
        assert!(told.contains("You get a turn"), "{told}");
        let t = &s.stage.threads[s.stage.find(42).unwrap()];
        assert_eq!((t.mode, &t.folder), (Mode::ReadOnly, &dir.0));
        assert_eq!(t.entries[0].from, Some(7));
        assert_eq!(
            (s.current, s.composer.field.as_str()),
            (Some(7), "Still writing")
        );
        let read = act(&mut s, "", (seat(7), Mode::ReadOnly), AppAction::Read(42)).unwrap();
        assert!(read.contains("Fix it"), "{read}");

        let own = s.stage.find(7).unwrap();
        assert_eq!(s.stage.threads[own].cues[0].trigger, Trigger::After(42));
        s.stage.threads[own].mode = Mode::Ask;
        s.stage.jobs.clear();
        s.stage.ended(seat(42), nimbeam_core::Outcome::Failed);
        crate::run_cues(&mut s, &dir.0, 1);
        let t = &s.stage.threads[s.stage.find(7).unwrap()];
        let last = t.entries.iter().rfind(|e| e.from.is_some()).unwrap();
        assert_eq!((last.from, t.mode), (Some(42), Mode::Ask));
        assert!(t.cues.is_empty() && s.stage.busy(7));
    }

    #[test]
    fn an_agent_has_one_later_turn_with_the_permissions_of_then() {
        let mut s = with_other();
        let dir = crate::state::test_helper::TempDir::new().unwrap();
        let own = s.stage.find(7).unwrap();
        s.stage.threads[own].folder = dir.0.clone();
        let mut wake = |minutes| {
            let action = AppAction::Wake(minutes, "Look at the checks".into());
            act(&mut s, &dir.0, (seat(7), Mode::Bypass), action).unwrap()
        };
        wake(90);
        wake(10);
        let cues = &s.stage.threads[own].cues;
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].trigger, Trigger::Instant(42 + 600_000));
        s.stage.threads[own].mode = Mode::Ask;
        s.now_ms += 600_000;
        crate::run_cues(&mut s, &dir.0, 1);
        let t = &s.stage.threads[own];
        assert!(t.cues.is_empty() && t.mode == Mode::Ask && s.stage.busy(7));
        assert_eq!(t.entries.last().unwrap().from, Some(7));
    }
}
