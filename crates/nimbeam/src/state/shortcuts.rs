use crate::*;
use cpui::{Key, KeyCode, Mods, Shortcut};
use nimbeam_core::{Chord, ShortcutScope, Theme};
use nimbeam_locale::t;
const NAMED: [(&str, Key, &str); 15] = [
    ("tab", Key::Tab, "⇥"),
    ("enter", Key::Enter, "↩"),
    ("escape", Key::Escape, "Esc"),
    ("backspace", Key::Backspace, "⌫"),
    ("space", Key::Space, "Space"),
    ("insert", Key::Insert, "Ins"),
    ("delete", Key::Delete, "⌦"),
    ("home", Key::Home, "↖"),
    ("end", Key::End, "↘"),
    ("pageup", Key::PageUp, "⇞"),
    ("pagedown", Key::PageDown, "⇟"),
    ("left", Key::Left, "←"),
    ("right", Key::Right, "→"),
    ("up", Key::Up, "↑"),
    ("down", Key::Down, "↓"),
];
pub fn key_input_for(name: &str) -> Option<KeyCode> {
    if name.chars().count() == 1 {
        return name.chars().next().map(KeyCode::Char);
    }
    Shortcut::parse(name).map(|c| c.key)
}
pub fn primary(m: Mods) -> bool {
    if cfg!(target_os = "macos") {
        m.cmd
    } else {
        m.ctrl
    }
}
pub fn modifiers(c: &Chord) -> Mods {
    let (cmd, ctrl) = if cfg!(target_os = "macos") {
        (c.primary, c.secondary)
    } else {
        (c.secondary, c.primary)
    };
    Mods {
        cmd,
        ctrl,
        alt: c.alt,
        shift: c.shift,
    }
}
pub fn recorded(key: KeyCode, mods: Mods) -> Option<Chord> {
    let name = match key {
        KeyCode::Char(ch) => ch.to_string(),
        KeyCode::Named(k) => Shortcut::new(k).to_text()?,
    };
    let chord = Chord {
        name,
        primary: primary(mods),
        secondary: if cfg!(target_os = "macos") {
            mods.ctrl
        } else {
            mods.cmd
        },
        alt: mods.alt,
        shift: mods.shift,
    };
    Chord::parse(&chord.text())
}
pub fn key_label(c: &Chord) -> String {
    let mut label = String::new();
    let parts = if cfg!(target_os = "macos") {
        [
            (c.secondary, "⌃"),
            (c.alt, "⌥"),
            (c.shift, "⇧"),
            (c.primary, "⌘"),
        ]
    } else {
        [
            (c.primary, "Ctrl+"),
            (c.secondary, "Super+"),
            (c.alt, "Alt+"),
            (c.shift, "Shift+"),
        ]
    };
    for (on, mark) in parts {
        if on {
            label.push_str(mark)
        }
    }
    if let Some((_, _, mark)) = NAMED.iter().find(|(name, _, _)| *name == c.name) {
        label.push_str(mark)
    } else {
        label.push_str(&c.name.to_uppercase())
    }
    label
}
pub fn shortcut(s: &State, title: &str) -> String {
    let action = match title {
        "Save queued prompt" | "Queue prompt" | "Send next prompt" => "Send",
        _ => title,
    };
    s.settings
        .bindings()
        .rows
        .iter()
        .find(|r| r.label == action && !r.keys.is_empty())
        .map(|r| key_label(&r.keys[0]))
        .unwrap_or_default()
}
fn prompt_menu(s: &State) -> bool {
    s.flow.menu == Some(FlowMenu::Prompt)
        || s.choosing
        || s.models.open
        || s.permissions.open
        || s.meters.open.is_some()
        || s.cue.open
}
pub fn escape_action(s: &State) -> Msg {
    if s.composer.voice.is_some() {
        return Msg::Compose(Writing::Speak);
    }
    if s.sending.drag.is_some() {
        return Msg::Prompt(PromptMsg::CancelDrag);
    }
    if s.timeline.renaming.is_some()
        || !s.in_settings && s.mentioning()
        || s.review.menu
        || s.pull.checks
        || s.pull.dialog().is_some()
    {
        return Msg::Dismiss;
    }
    if s.in_settings {
        return Msg::Settings(false);
    }
    if let Some(id) = s.current
        && let Some(k) = s.stage.question(id)
        && s.stage.questions[k].confirming
    {
        let q = &s.stage.questions[k];
        return Msg::ConfirmAlways(q.seat, q.ask.id.clone(), false);
    }
    if s.reading.search.open {
        return Msg::Read(Read::Close);
    }
    if s.review.find.open {
        return Msg::Inspect(Inspect::Close);
    }
    if s.sending.revision.is_some() {
        return Msg::Prompt(PromptMsg::Cancel);
    }
    Msg::Halt
}
pub fn tab_command_disabled(s: &State, id: &str) -> bool {
    !s.settings.prefs.thread_tabs
        && matches!(id, "previous_tab" | "next_tab" | "close_tab" | "reopen_tab")
}

pub fn command(s: &State, id: &str) -> Option<Msg> {
    if tab_command_disabled(s, id) {
        return None;
    }
    if s.file.open() {
        return Some(Msg::File(match id {
            "close_file" => FileMsg::Close,
            "save" => FileMsg::Save,
            "open_editor" => FileMsg::External,
            _ if !s.file.message.is_empty() => return None,
            "find" => FileMsg::Find,
            "find_next" | "find_previous" => FileMsg::Next(id == "find_previous"),
            _ => return None,
        }));
    }
    if let Some(n) = id.strip_prefix("open_thread_") {
        return Some(Msg::Timeline(TimelineMsg::Number(
            n.parse::<usize>().ok()?.checked_sub(1)?,
        )));
    }
    let show = |section| Msg::Preference(Preference::Show(section));
    let review = s.review.open;
    Some(match id {
        "new_thread" => Msg::New,
        "search" => Msg::Timeline(TimelineMsg::Search),
        "next_question" => Msg::Timeline(TimelineMsg::Question),
        "settings" => show(s.settings_section()),
        "settings_general" => show(Section::General),
        "settings_appearance" => show(Section::Appearance),
        "settings_agents" => show(Section::Agents),
        "settings_usage" => show(Section::Usage),
        "settings_routines" => show(Section::Routines),
        "settings_prompts" => show(Section::Prompts),
        "settings_workflows" => show(Section::Workflows),
        "settings_servers" => show(Section::Servers),
        "settings_threads" => show(Section::Threads),
        "settings_phones" => show(Section::Phones),
        "settings_network" => show(Section::Network),
        "settings_storage" => show(Section::Storage),
        "settings_shortcuts" => show(Section::Shortcuts),
        "settings_archive" => show(Section::Archive),
        "settings_about" => show(Section::About),
        "toggle_theme" => Msg::Preference(Preference::Theme(if s.is_dark() {
            Theme::Light
        } else {
            Theme::Dark
        })),
        "toggle_sidebar" => Msg::Timeline(TimelineMsg::Hide),
        "close_or_stop" => escape_action(s),
        "previous_thread" | "next_thread" => Msg::Timeline(TimelineMsg::Next(id == "next_thread")),
        "undo" if s.inbox.undo.is_some() && !s.timeline.editing => Msg::Inbox(InboxMsg::Undo),
        _ if s.in_settings => return None,
        "previous_tab" | "next_tab" if s.tabs.visible() => {
            Msg::Open(s.tabs.neighbour(s.current, id == "next_tab")?)
        }
        "close_tab" => Msg::Tab(TabMsg::Close(s.current?, CloseTabs::One)),
        "reopen_tab" if s.tabs.can_reopen() => Msg::Tab(TabMsg::Reopen),
        "toggle_terminal" => Msg::Terminal,
        "archive_thread" => Msg::Archive(s.current?),
        "attach" => Msg::Compose(Writing::Attach),
        "model_menu"
            if s.sending.revision.is_none()
                && s.stage.available.contains(&s.setup.lead())
                && has_models(s) =>
        {
            Msg::Model(ModelMsg::Open)
        }
        "orchestra" if s.sending.revision.is_none() => Msg::Orchestra(!s.setup.orchestra),
        "cue" if s.sending.revision.is_none() && s.ready() && s.git.first.is_none() => {
            Msg::Cue(CueMsg::Open)
        }
        _ if s.current.is_none() => return None,
        "stop" => Msg::Stop,
        "allow" | "deny" if !s.timeline.search.open && s.stage.question(s.current?).is_some() => {
            Msg::Activity(ActivityMsg::Key(id == "allow"))
        }
        "settle" => Msg::Inbox(InboxMsg::Settle(s.current?)),
        "snooze" => Msg::Inbox(InboxMsg::Times),
        "changes" => Msg::Changes,
        "files" => Msg::Read(Read::Menu),
        "copy" if !review => Msg::PickCopy,
        "copy_last_reply" => Msg::Read(Read::LastReply),
        "open_editor" => Msg::Read(Read::Open(Destination::Editor)),
        "find" => {
            if review {
                Msg::Inspect(Inspect::Find)
            } else {
                Msg::Read(Read::Find)
            }
        }
        "find_next" | "find_previous" => {
            let back = id == "find_previous";
            if review && s.review.find.open {
                Msg::Inspect(Inspect::Move(back))
            } else if !review && s.reading.search.open {
                Msg::Read(Read::Move(back))
            } else {
                return None;
            }
        }
        "page_up" | "page_down" if review => Msg::Inspect(Inspect::Page(id == "page_down")),
        _ => return None,
    })
}
fn matches_chord(c: &Chord, key: Shortcut) -> bool {
    key.mods == modifiers(c) && Some(key.key) == key_input_for(&c.name)
}
pub fn window_keys(s: &State, key: Shortcut) -> Option<Msg> {
    if key == Shortcut::new(Key::Escape) {
        if !s.git.untrusted.is_empty() {
            return Some(Msg::Dismiss);
        }
        if s.file.open() {
            return Some(Msg::File(FileMsg::Escape));
        }
    }
    if s.project.draft.is_some() {
        return (key == Shortcut::new(Key::Escape)).then_some(Msg::Project(ProjectMsg::Cancel));
    }
    if key == Shortcut::new(Key::Escape) {
        if s.page.recorder.is_some()
            || s.page.confirm.is_some()
            || s.page.menu.is_some()
            || s.popup.is_some()
            || prompt_menu(s)
            || s.pictures.edit.is_some()
            || s.servers.edit.is_some()
            || s.custom.edit.is_some()
            || s.tabs.menu.is_some()
            || s.review.menu
            || s.history.menu.is_some()
            || s.history.asking
            || s.git.confirm
            || s.library.edit.is_some()
            || s.import.open
            || s.host.open
            || s.remotes.adding.is_some()
            || s.remote()
                .is_some_and(|i| s.remotes.list[i].session.panel.is_some())
        {
            return Some(Msg::Dismiss);
        }
        if s.review.writing.is_some() && !s.in_settings {
            return Some(Msg::Review(ReviewMsg::Cancel));
        }
        let escape = escape_action(s);
        if !matches!(escape, Msg::Halt) {
            return Some(escape);
        }
    }
    if let Some(r) = &s.page.recorder {
        return r.conflict.is_empty().then(|| {
            Msg::Preference(Preference::Shortcut(BindingEdit::Capture(recorded(
                key.key, key.mods,
            ))))
        });
    }
    if s.in_settings && s.page.section == Section::Workflows && s.page.confirm.is_none() {
        let canvas = s.flow.step.is_none() && s.flow.held.is_none();
        match edit_key(key.key, key.mods) {
            EditKey::Undo => return canvas.then_some(Msg::Flow(FlowMsg::Undo)),
            EditKey::Redo => return canvas.then_some(Msg::Flow(FlowMsg::Redo)),
            _ => {}
        }
    }
    bind_commands(s, key).filter(|msg| s.remote().is_none() || reaches_remote(msg))
}
/// Whether a menu, a dialog or a find bar is open that Escape would close first.
pub fn is_covered(s: &State) -> bool {
    let escape = window_keys(s, Shortcut::new(Key::Escape));
    s.timeline.search.open
        || !s.git.untrusted.is_empty()
        || !matches!(escape, None | Some(Msg::Halt | Msg::Stop))
}
pub fn bind_commands(s: &State, key: Shortcut) -> Option<Msg> {
    for row in &s.settings.bindings().rows {
        if matches!(
            row.scope,
            ShortcutScope::Prompt | ShortcutScope::Menu | ShortcutScope::Field
        ) {
            continue;
        }
        if row.id == "close_tab" && !s.tabs.visible() && key == Shortcut::command('w') {
            continue;
        }
        if row.keys.iter().any(|c| matches_chord(c, key))
            && let Some(msg) = command(s, &row.id)
            && (key != Shortcut::new(Key::Escape) || matches!(msg, Msg::Halt | Msg::Stop))
        {
            return Some(msg);
        }
    }
    None
}
pub fn prompt_command(s: &State, key: KeyCode, mods: Mods) -> Option<Msg> {
    let row = s.settings.bindings().rows.iter().find(|r| {
        r.scope == ShortcutScope::Prompt
            && r.keys
                .iter()
                .any(|c| matches_chord(c, Shortcut { key, mods }))
    })?;
    Some(match row.id.as_str() {
        "send" => Msg::Send,
        "new_line" => Msg::Editor(EditorMsg::InsertLine),
        "send_background" => Msg::Prompt(PromptMsg::Background),
        "ask_aside" => Msg::Side(SideMsg::Ask(None)),
        "previous_prompt" | "next_prompt" => {
            let back = row.id == "previous_prompt";
            let c = &s.composer;
            if !c.selection.is_empty() || c.history.is_none() && (!back || !c.field.is_empty()) {
                return None;
            }
            let at = c.selection.start;
            let rest = if back {
                c.field.get(..at)
            } else {
                c.field.get(at..)
            };
            if rest.is_some_and(|text| !text.contains('\n')) {
                Msg::Compose(Writing::History(back))
            } else {
                return None;
            }
        }
        "next_mode" if s.sending.revision.is_none() => Msg::Mode(ModeMsg::Next),
        _ => return None,
    })
}
pub fn scoped_key(s: &State, id: &str, key: Shortcut, focused: bool) -> bool {
    let bindings = s.settings.bindings();
    let Some(&at) = bindings.index.get(id) else {
        return false;
    };
    let edge = matches!(id, "menu_first" | "menu_last")
        && matches!(key.key, KeyCode::Named(Key::Home | Key::End))
        && key.mods == Mods::default();
    if focused && id != "menu_expand" && !edge && edit_key(key.key, key.mods) != EditKey::Pass {
        return false;
    }
    bindings.rows[at].keys.iter().any(|c| matches_chord(c, key))
}
pub fn shortcut_notice(s: &mut State) -> bool {
    let notice = &s.settings.bindings().notice;
    let notice = match notice.strip_prefix("Invalid shortcuts · ") {
        Some(names) => t!("Invalid shortcuts · {names}", names),
        None => notice.clone(),
    };
    if notice == s.page.shortcut_notice
        || !s.notice.is_empty() && s.notice != s.page.shortcut_notice
    {
        return false;
    }
    s.page.shortcut_notice.clone_from(&notice);
    s.notice = notice;
    true
}
pub fn edit_key(key: KeyCode, mods: Mods) -> EditKey {
    use KeyCode::{Char, Named};
    let mac = cfg!(target_os = "macos");
    let secondary = if mac { mods.ctrl } else { mods.cmd };
    if let Char(ch) = key {
        let ch = ch.to_ascii_lowercase();
        if primary(mods) && !mods.alt && !secondary && (!mods.shift || ch == 'z') {
            return match ch {
                'a' => EditKey::SelectAll,
                'c' => EditKey::Copy,
                'x' => EditKey::Cut,
                'v' => EditKey::Paste,
                'z' if mods.shift => EditKey::Redo,
                'z' => EditKey::Undo,
                'y' if !mac => EditKey::Redo,
                _ => EditKey::Pass,
            };
        }
        if mac && mods.ctrl && !mods.cmd && !mods.alt {
            return match ch {
                'a' | 'e' => EditKey::Move {
                    unit: CaretUnit::Line,
                    right: ch == 'e',
                    extend: mods.shift,
                },
                'b' | 'f' => EditKey::Move {
                    unit: CaretUnit::Grapheme,
                    right: ch == 'f',
                    extend: mods.shift,
                },
                'd' | 'h' => EditKey::Delete {
                    unit: CaretUnit::Grapheme,
                    right: ch == 'd',
                },
                'k' | 'u' => EditKey::Delete {
                    unit: CaretUnit::Line,
                    right: ch == 'k',
                },
                _ => EditKey::Pass,
            };
        }
    }
    if secondary {
        return EditKey::Pass;
    }
    let unit = if mac && mods.cmd {
        CaretUnit::Line
    } else if mods.alt || primary(mods) {
        CaretUnit::Word
    } else {
        CaretUnit::Grapheme
    };
    match key {
        Named(Key::Backspace | Key::Delete) | Char('\x08') => EditKey::Delete {
            unit,
            right: key == Named(Key::Delete),
        },
        Named(Key::Home | Key::End | Key::Left | Key::Right) => EditKey::Move {
            unit: if matches!(key, Named(Key::Home | Key::End)) {
                CaretUnit::Line
            } else {
                unit
            },
            right: matches!(key, Named(Key::End | Key::Right)),
            extend: mods.shift,
        },
        _ => EditKey::Pass,
    }
}
pub enum Reply {
    Send(Msg),
    Take,
    Pass,
}
pub fn prompt_key(s: &State, key: KeyCode, mods: Mods) -> Option<Msg> {
    use KeyCode::Named;
    if s.composer.composing {
        return None;
    }
    if key == Named(Key::Escape) && mods == Mods::default() && prompt_menu(s) {
        return Some(Msg::Dismiss);
    }
    if s.mentioning() && mods == Mods::default() {
        match key {
            Named(Key::Enter | Key::Tab) => {
                return Some(Msg::Compose(Writing::Mention(s.composer.mentions.selected)));
            }
            Named(Key::Up | Key::Down) => {
                return Some(Msg::Compose(Writing::Move(key == Named(Key::Down))));
            }
            Named(Key::Escape) => return Some(Msg::Compose(Writing::Dismiss)),
            _ => {}
        }
    }
    if key == Named(Key::Tab) && mods == Mods::default() && s.suggestion().is_some() {
        return Some(Msg::Compose(Writing::Suggested));
    }
    (edit_key(key, mods) != EditKey::Paste)
        .then(|| prompt_command(s, key, mods))
        .flatten()
}
fn line_edit(key: KeyCode, mods: Mods) -> Option<LineEdit> {
    use KeyCode::{Char, Named};
    let main = primary(mods) && !mods.alt;
    Some(match key {
        Named(Key::Tab) if !mods.cmd && !mods.ctrl && mods.shift => LineEdit::Outdent,
        Named(Key::Tab) if !mods.cmd && !mods.ctrl => LineEdit::Tab,
        Named(Key::Up | Key::Down) if mods.alt && !mods.cmd && !mods.ctrl => {
            let down = key == Named(Key::Down);
            if mods.shift {
                LineEdit::Copy { down }
            } else {
                LineEdit::Move { down }
            }
        }
        Char('/') if main && !mods.shift => LineEdit::Comment,
        Char('k' | 'K') if main && mods.shift => LineEdit::Delete,
        _ => return None,
    })
}
pub fn file_key(s: &State, key: KeyCode, mods: Mods, time: u64) -> Reply {
    use KeyCode::Named;
    let p = &s.file.page;
    if !p.marked.is_empty() || key == Named(Key::Enter) && time != 0 && time <= p.ended {
        return Reply::Take;
    }
    if (mods.cmd || mods.ctrl || mods.alt)
        && matches!(
            key,
            Named(Key::Enter | Key::Tab | Key::PageUp | Key::PageDown | Key::Space)
        )
        && s.settings.bindings().rows.iter().any(|r| {
            matches!(r.scope, ShortcutScope::File | ShortcutScope::Shared)
                && r.keys
                    .iter()
                    .any(|c| matches_chord(c, Shortcut { key, mods }))
        })
    {
        return Reply::Pass;
    }
    if let Some(command) = line_edit(key, mods) {
        return Reply::Send(Msg::File(FileMsg::Lines(command)));
    }
    Reply::Send(Msg::File(match key {
        Named(Key::Enter) => FileMsg::Input(EditorMsg::InsertLine),
        Named(Key::Up | Key::Down) => {
            FileMsg::Input(EditorMsg::Vertical(key == Named(Key::Down), mods))
        }
        Named(Key::Home | Key::End) if primary(mods) => {
            FileMsg::Input(EditorMsg::Vertical(key == Named(Key::End), mods))
        }
        Named(Key::PageUp | Key::PageDown) => FileMsg::Wheel(
            0.,
            p.count as f32
                * if key == Named(Key::PageUp) {
                    -p.row_h
                } else {
                    p.row_h
                },
        ),
        Named(Key::Space) if !mods.cmd && !mods.ctrl => {
            FileMsg::Input(EditorMsg::Type(" ".into(), time))
        }
        _ => {
            let edit = edit_key(key, mods);
            if edit == EditKey::Pass {
                return Reply::Pass;
            }
            FileMsg::Input(EditorMsg::Edit(edit))
        }
    }))
}
