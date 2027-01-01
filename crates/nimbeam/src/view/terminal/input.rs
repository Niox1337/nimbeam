//! Keyboard, IME, pointer, wheel, selection, mouse reporting, and link handling for the terminal.

use crate::terminal::Conversation;
use cpui::{CursorIcon, Key, KeyCode, Response, Shortcut, Ui};
use winc_pty::input::{self, Button, Key as TermKey, Mods as TermMods, MouseAction};
use winc_pty::protocol::Modes;

use super::{GridGeometry, TerminalAction};
use crate::terminal::Terminals;
use crate::terminal::link::LinkTarget;
use crate::terminal::tab::{Selection, Unit};

// All named keys claimed while the terminal grid has focus.
pub(super) const TERMINAL_KEYS: &[Key] = &[
    Key::Tab,
    Key::Escape,
    Key::PageUp,
    Key::PageDown,
    Key::Insert,
    Key::F1,
    Key::F2,
    Key::F3,
    Key::F4,
    Key::F5,
    Key::F6,
    Key::F7,
    Key::F8,
    Key::F9,
    Key::F10,
    Key::F11,
    Key::F12,
];

// Processes keyboard, IME, clipboard, pointer, and wheel events for the terminal grid.
pub(super) fn handle_grid_input(
    ui: &mut Ui<'_>,
    terminals: &mut Terminals,
    conversation: Conversation,
    resp: &Response,
    geom: &GridGeometry,
    action: &mut TerminalAction,
) {
    if let Some(copied) = terminals.take_copied_text() {
        ui.copy_text(copied);
    }
    let focused = resp.focused();
    terminals.set_focus(conversation, focused);

    let ime_data = ui.ime_on(resp).map(|ime| {
        (
            ime.preedit().to_owned(),
            ime.preedit_cursor(),
            ime.text().to_owned(),
            ime.pasted(),
        )
    });
    if let Some((preedit, preedit_cursor, ime_text, pasted)) = ime_data {
        if terminals.preedit != preedit || terminals.preedit_cursor != preedit_cursor {
            terminals.preedit = preedit;
            terminals.preedit_cursor = preedit_cursor;
            terminals.bump();
        }
        if let Some(tab) = terminals.active_tab(conversation) {
            let caret = geom.cursor_rect(tab);
            ui.set_ime_caret(resp, caret);
        }
        if focused {
            let live = terminals.pending_paste.is_none()
                && !terminals.crashed
                && (terminals.active_tab(conversation)).is_some_and(|t| t.ended.is_none());
            handle_keyboard(ui, terminals, conversation, &ime_text, pasted);
            if live {
                ui.take_key(Key::Escape);
            }
        }
    } else if !terminals.preedit.is_empty() {
        terminals.preedit.clear();
        terminals.preedit_cursor = None;
        terminals.bump();
    }

    handle_pointer(ui, terminals, conversation, resp, geom, action);
}

fn handle_keyboard(
    ui: &mut Ui<'_>,
    terminals: &mut Terminals,
    conversation: Conversation,
    ime_text: &str,
    pasted: bool,
) {
    // Take Tab so it reaches the shell instead of moving UI focus away.
    let shortcuts: Vec<Shortcut> = ui.input().shortcuts.clone();
    let keys: Vec<Key> = ui.input().keys.clone();
    let had_tab = ui.take_key(Key::Tab);

    if terminals.pending_paste.is_some() {
        if ui.take_key(Key::Enter) {
            terminals.confirm_paste(true)
        }
        return;
    }

    let Some(tab_meta) = terminals
        .active_tab(conversation)
        .map(|t| (t.modes, t.keyboard, t.ended.is_some(), t.grid_rows()))
    else {
        return;
    };
    let (modes, keyboard, ended, grid_rows) = tab_meta;

    let stopped = ended || terminals.crashed;
    if stopped {
        if shortcuts
            .iter()
            .any(|s| s.key == KeyCode::Named(Key::Enter))
            || keys.contains(&Key::Enter)
        {
            terminals.restart_active(conversation);
            return;
        }
    } else if pasted {
        let text = if !ime_text.is_empty() {
            ime_text.to_owned()
        } else {
            ui.clipboard_text().unwrap_or_default()
        };
        if !text.is_empty() {
            terminals.paste_text(conversation, text);
        }
        return;
    }

    let mut handled_text = false;
    for shortcut in &shortcuts {
        let m = shortcut.mods;
        let cmd = if cfg!(target_os = "macos") {
            m.cmd
        } else {
            m.ctrl && m.shift
        };
        if cmd {
            match shortcut.key {
                KeyCode::Char('c') => {
                    if let Some(text) = terminals.request_copy(conversation) {
                        ui.copy_text(text);
                    }
                    handled_text = true;
                    continue;
                }
                KeyCode::Char('a') if cfg!(target_os = "macos") => {
                    if let Some(tab) = terminals.active_tab_mut(conversation) {
                        tab.select_all();
                        terminals.bump();
                    }
                    handled_text = true;
                    continue;
                }
                KeyCode::Char('k') if !stopped => {
                    terminals.clear_active(conversation);
                    handled_text = true;
                    continue;
                }
                KeyCode::Char('f') => {
                    terminals.open_find(conversation);
                    handled_text = true;
                    continue;
                }
                _ => {}
            }
        }
        if !cfg!(target_os = "macos")
            && m.ctrl
            && !m.shift
            && !m.alt
            && shortcut.key == KeyCode::Char('f')
        {
            terminals.open_find(conversation);
            handled_text = true;
            continue;
        }
        if shortcut.key == KeyCode::Named(Key::Escape)
            && !m.shift
            && !m.ctrl
            && !m.alt
            && !m.cmd
            && terminals
                .find
                .as_ref()
                .zip(terminals.active_tab(conversation))
                .is_some_and(|(f, t)| f.tab == t.id)
        {
            terminals.close_find();
            handled_text = true;
            continue;
        }
        if m.shift
            && !m.ctrl
            && !m.alt
            && !m.cmd
            && !modes.has(Modes::ALT_SCREEN)
            && matches!(shortcut.key, KeyCode::Named(Key::PageUp | Key::PageDown))
        {
            let page = grid_rows.saturating_sub(1).max(1) as isize;
            let delta = if shortcut.key == KeyCode::Named(Key::PageUp) {
                page
            } else {
                -page
            };
            scroll_lines(terminals, conversation, delta);
            handled_text = true;
            continue;
        }

        if stopped {
            continue;
        }
        if let Some(bytes) = encode_shortcut(*shortcut, modes, keyboard, !ime_text.is_empty()) {
            if matches!(shortcut.key, KeyCode::Char(_)) {
                handled_text = true;
            }
            terminals.write_input(conversation, &bytes);
        }
    }

    if stopped {
        return;
    }

    // Handles direct Key injections such as tests calling Harness::key without Shortcut entries.
    if shortcuts.is_empty() {
        for key in &keys {
            if let Some(bytes) = encode_named_key(*key, TermMods::default(), modes, keyboard) {
                terminals.write_input(conversation, &bytes);
            }
        }
        if had_tab && !keys.contains(&Key::Tab) {
            let mut bytes = Vec::new();
            if input::encode(
                TermKey::Tab,
                TermMods::default(),
                modes,
                keyboard,
                &mut bytes,
            ) {
                terminals.write_input(conversation, &bytes);
            }
        }
    }

    if !handled_text && !ime_text.is_empty() {
        if let Some(tab) = terminals.active_tab_mut(conversation) {
            tab.selection = None;
        }
        let mut bytes = Vec::new();
        input::encode(
            TermKey::Text(ime_text),
            TermMods::default(),
            modes,
            keyboard,
            &mut bytes,
        );
        terminals.write_input(conversation, &bytes);
    }
}

fn encode_shortcut(
    shortcut: Shortcut,
    modes: Modes,
    keyboard: u8,
    has_ime_text: bool,
) -> Option<Vec<u8>> {
    let m = shortcut.mods;
    let editing = !modes.has(Modes::ALT_SCREEN) && keyboard == 0;
    if cfg!(target_os = "macos") && m.cmd {
        return match shortcut.key {
            KeyCode::Named(Key::Left) if editing => Some(vec![0x01]),
            KeyCode::Named(Key::Right) if editing => Some(vec![0x05]),
            KeyCode::Named(Key::Backspace) if editing => Some(vec![0x15]),
            _ => None,
        };
    }
    if m.alt && !m.ctrl && editing {
        match shortcut.key {
            KeyCode::Named(Key::Left) => return Some(b"\x1bb".to_vec()),
            KeyCode::Named(Key::Right) => return Some(b"\x1bf".to_vec()),
            KeyCode::Named(Key::Backspace) => return Some(b"\x1b\x7f".to_vec()),
            _ => {}
        }
    }
    let mods = TermMods {
        shift: m.shift,
        alt: m.alt,
        ctrl: m.ctrl,
    };
    match shortcut.key {
        KeyCode::Named(key) => encode_named_key(key, mods, modes, keyboard),
        KeyCode::Char(c) if m.ctrl || (m.alt && !has_ime_text) => {
            let ch = if m.shift && keyboard == 0 {
                shifted(c)
            } else {
                c
            };
            let mut bytes = Vec::new();
            input::encode(TermKey::Char(ch), mods, modes, keyboard, &mut bytes).then_some(bytes)
        }
        KeyCode::Char(_) => None,
    }
}

fn encode_named_key(key: Key, mods: TermMods, modes: Modes, keyboard: u8) -> Option<Vec<u8>> {
    let term_key = match key {
        Key::Enter => TermKey::Enter,
        Key::Tab => TermKey::Tab,
        Key::Backspace => TermKey::Backspace,
        Key::Escape => TermKey::Escape,
        Key::Up => TermKey::Up,
        Key::Down => TermKey::Down,
        Key::Left => TermKey::Left,
        Key::Right => TermKey::Right,
        Key::Home => TermKey::Home,
        Key::End => TermKey::End,
        Key::PageUp => TermKey::PageUp,
        Key::PageDown => TermKey::PageDown,
        Key::Insert => TermKey::Insert,
        Key::Delete => TermKey::Delete,
        Key::Space if mods.ctrl || mods.alt => TermKey::Char(' '),
        Key::Space => return None,
        Key::F1 => TermKey::F(1),
        Key::F2 => TermKey::F(2),
        Key::F3 => TermKey::F(3),
        Key::F4 => TermKey::F(4),
        Key::F5 => TermKey::F(5),
        Key::F6 => TermKey::F(6),
        Key::F7 => TermKey::F(7),
        Key::F8 => TermKey::F(8),
        Key::F9 => TermKey::F(9),
        Key::F10 => TermKey::F(10),
        Key::F11 => TermKey::F(11),
        Key::F12 => TermKey::F(12),
        _ => return None,
    };
    let mut bytes = Vec::new();
    input::encode(term_key, mods, modes, keyboard, &mut bytes).then_some(bytes)
}

fn shifted(c: char) -> char {
    const PAIRS: [(char, char); 21] = [
        ('1', '!'),
        ('2', '@'),
        ('3', '#'),
        ('4', '$'),
        ('5', '%'),
        ('6', '^'),
        ('7', '&'),
        ('8', '*'),
        ('9', '('),
        ('0', ')'),
        ('-', '_'),
        ('=', '+'),
        ('[', '{'),
        (']', '}'),
        ('\\', '|'),
        (';', ':'),
        ('\'', '"'),
        (',', '<'),
        ('.', '>'),
        ('/', '?'),
        ('`', '~'),
    ];
    if c.is_ascii_lowercase() {
        return c.to_ascii_uppercase();
    }
    PAIRS
        .iter()
        .find(|&&(from, _)| from == c)
        .map_or(c, |&(_, to)| to)
}

#[derive(Clone, Copy, Default)]
struct DragState {
    mode: DragMode,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DragMode {
    #[default]
    None,
    Select,
    Mouse(Button),
}

fn handle_pointer(
    ui: &mut Ui<'_>,
    terminals: &mut Terminals,
    conversation: Conversation,
    resp: &Response,
    geom: &GridGeometry,
    action: &mut TerminalAction,
) {
    let pointer = ui.pointer();
    let shift = ui.input().shift;
    let command = ui.input().command;
    let pressed = ui.input().pressed;
    let down = ui.input().down;
    let released = ui.input().released;
    let secondary = ui.input().secondary;
    let middle_pressed = ui.input().middle_pressed;
    let middle_released = ui.input().middle_released;
    let scroll = ui.input().scroll;

    let wants_mouse = terminals
        .active_tab(conversation)
        .is_some_and(|t| t.ended.is_none() && input::wants_mouse(t.modes));
    let reports_mouse = !shift && wants_mouse;

    if !reports_mouse
        && terminals.active_tab(conversation).is_some()
        && ui.context_menu(resp).children(|ui| {
            let mut item = ui.menu_item(nimbeam_locale::t!("Copy terminal output"));
            if let Some(icon) = super::super::widgets::common_symbol("doc.on.doc") {
                item = item.icon(icon);
            }
            item.clicked()
        }) == Some(true)
    {
        super::copy_output(ui, terminals, conversation);
        ui.focus(resp);
    }

    // Hover link detection and cursor icon.
    if let Some((x, y)) = pointer.filter(|_| resp.hovered()) {
        let point = terminals
            .active_tab(conversation)
            .and_then(|tab| geom.point_at(tab, x, y, false));
        terminals.update_link(conversation, point, command);
        if terminals.link.is_some() {
            ui.set_cursor(CursorIcon::Pointer);
        } else if reports_mouse {
            ui.set_cursor(CursorIcon::Default);
        } else {
            ui.set_cursor(CursorIcon::Text);
        }
        if let Some(tip) = terminals.pointed.as_ref().map(|l| match &l.target {
            LinkTarget::Url(u) => u.clone(),
            LinkTarget::File { path, line, col } => {
                let mut s = path.display().to_string();
                if let Some(line) = line {
                    s.push_str(&format!(":{line}"));
                    if let Some(col) = col {
                        s.push_str(&format!(":{col}"));
                    }
                }
                s
            }
        }) {
            ui.tooltip(resp, tip);
        }
    } else if terminals.pointed.is_some() || terminals.link.is_some() {
        terminals.update_link(conversation, None, false);
    }

    // Wheel scrolling.
    if resp.hovered() && scroll != 0.0 {
        handle_wheel(
            ui,
            terminals,
            conversation,
            geom,
            -scroll,
            reports_mouse,
            pointer,
        );
    }

    let mut drag = ui.local(("term_drag", conversation), DragState::default);
    let on_scrollbar = pointer.is_some_and(|(x, _)| x >= geom.area.right() - super::PAD_X)
        && terminals
            .active_tab(conversation)
            .is_some_and(|tab| tab.scroll_position().0 > 0.);

    if resp.hovered() && pressed {
        ui.focus(resp);
        if command && let Some(target) = terminals.take_clicked_link() {
            match target {
                LinkTarget::Url(url) => action.open_url = Some(url),
                LinkTarget::File { path, line, col } => {
                    action.open_file = Some(super::FileLink { path, line, col });
                }
            }
            return;
        }
        if let Some((x, y)) = pointer {
            if reports_mouse {
                report_mouse(
                    terminals,
                    conversation,
                    geom,
                    Button::Left,
                    MouseAction::Press,
                    (x, y),
                    shift,
                );
                drag.mode = DragMode::Mouse(Button::Left);
            } else if !on_scrollbar {
                start_selection(
                    terminals,
                    conversation,
                    geom,
                    (x, y),
                    shift,
                    wants_mouse,
                    resp.clicks(),
                );
                drag.mode = DragMode::Select;
            }
        }
    } else if resp.hovered() && secondary && reports_mouse {
        ui.focus(resp);
        if let Some((x, y)) = pointer {
            report_mouse(
                terminals,
                conversation,
                geom,
                Button::Right,
                MouseAction::Press,
                (x, y),
                shift,
            );
            report_mouse(
                terminals,
                conversation,
                geom,
                Button::Right,
                MouseAction::Release,
                (x, y),
                shift,
            );
        }
    } else if resp.hovered() && middle_pressed && reports_mouse {
        ui.focus(resp);
        if let Some((x, y)) = pointer {
            report_mouse(
                terminals,
                conversation,
                geom,
                Button::Middle,
                MouseAction::Press,
                (x, y),
                shift,
            );
            drag.mode = DragMode::Mouse(Button::Middle);
        }
    } else if resp.clicked()
        && resp.clicks() >= 2
        && !reports_mouse
        && !on_scrollbar
        && let Some((x, y)) = pointer
    {
        let unit = if resp.clicks() == 2 {
            Unit::Word
        } else {
            Unit::Line
        };
        if let Some(tab) = terminals.active_tab_mut(conversation)
            && let Some(anchor) = geom.point_at(tab, x, y, false)
        {
            tab.selection = Some(Selection {
                anchor,
                head: anchor,
                unit,
            });
            terminals.bump();
        }
    }

    if down && let Some((x, y)) = pointer {
        match drag.mode {
            DragMode::Select => {
                scroll_selection(ui, terminals, conversation, geom, y);
                if let Some(tab) = terminals.active_tab_mut(conversation) {
                    let between = tab.selection.is_some_and(|s| s.unit == Unit::Char);
                    if let Some(head) = geom.point_at(tab, x, y, between)
                        && let Some(sel) = &mut tab.selection
                    {
                        sel.head = head;
                        terminals.bump();
                    }
                }
            }
            DragMode::Mouse(button) => {
                let cell = terminals
                    .active_tab(conversation)
                    .and_then(|tab| geom.cell_at(tab, x, y));
                if cell != terminals.last_mouse_cell {
                    report_mouse(
                        terminals,
                        conversation,
                        geom,
                        button,
                        MouseAction::Motion,
                        (x, y),
                        shift,
                    );
                }
            }
            DragMode::None => {}
        }
    } else if !down
        && resp.hovered()
        && reports_mouse
        && let Some((x, y)) = pointer
    {
        let wants_motion = terminals
            .active_tab(conversation)
            .is_some_and(|t| t.modes.has(Modes::MOUSE_MOTION));
        if wants_motion {
            let cell = terminals
                .active_tab(conversation)
                .and_then(|tab| geom.cell_at(tab, x, y));
            if cell != terminals.last_mouse_cell {
                report_mouse(
                    terminals,
                    conversation,
                    geom,
                    Button::None,
                    MouseAction::Motion,
                    (x, y),
                    shift,
                );
            }
        }
    }

    if released || middle_released {
        match drag.mode {
            DragMode::Mouse(button) => {
                if let Some((x, y)) = pointer {
                    report_mouse(
                        terminals,
                        conversation,
                        geom,
                        button,
                        MouseAction::Release,
                        (x, y),
                        shift,
                    );
                }
            }
            DragMode::Select => {
                if let Some(tab) = terminals.active_tab_mut(conversation)
                    && tab.selection_range().is_none()
                {
                    tab.selection = None;
                    terminals.bump();
                }
            }
            DragMode::None => {}
        }
        drag.mode = DragMode::None;
    }

    ui.local_mut(("term_drag", conversation), DragState::default, |state| {
        *state = drag;
    });
}

/// Scrolls while a selection is dragged past the first or the last line.
fn scroll_selection(
    ui: &mut Ui<'_>,
    terminals: &mut Terminals,
    conversation: Conversation,
    geom: &GridGeometry,
    y: f32,
) {
    let Some(tab) = terminals.active_tab_mut(conversation) else {
        return;
    };
    let view = geom.view_rect(tab);
    let past = (view.y - y).max(0.) - (y - view.bottom()).max(0.);
    if past == 0. {
        return;
    }
    let (from, _) = tab.scroll_position();
    let lines = (past / geom.line_height.max(1.)).clamp(-1., 1.);
    tab.set_scroll_position(from + f64::from(lines));
    if tab.scroll_position().0 != from {
        terminals.fetch_history(conversation);
        ui.request_repaint();
    }
}

fn start_selection(
    terminals: &mut Terminals,
    conversation: Conversation,
    geom: &GridGeometry,
    (x, y): (f32, f32),
    shift: bool,
    wants_mouse: bool,
    clicks: u32,
) {
    if shift
        && !wants_mouse
        && let Some(tab) = terminals.active_tab_mut(conversation)
        && let Some(head) = geom.point_at(tab, x, y, true)
        && let Some(sel) = &mut tab.selection
    {
        sel.head = head;
        terminals.bump();
        return;
    }
    let unit = match clicks {
        2 => Unit::Word,
        3.. => Unit::Line,
        _ => Unit::Char,
    };
    if let Some(tab) = terminals.active_tab_mut(conversation)
        && let Some(anchor) = geom.point_at(tab, x, y, unit == Unit::Char)
    {
        tab.selection = Some(Selection {
            anchor,
            head: anchor,
            unit,
        });
        terminals.bump();
    }
}

fn report_mouse(
    terminals: &mut Terminals,
    conversation: Conversation,
    geom: &GridGeometry,
    button: Button,
    action: MouseAction,
    (x, y): (f32, f32),
    shift: bool,
) {
    let Some((cell, modes)) = terminals
        .active_tab(conversation)
        .and_then(|tab| Some((geom.cell_at(tab, x, y)?, tab.modes)))
    else {
        return;
    };
    let mods = TermMods {
        shift,
        alt: false,
        ctrl: false,
    };
    let mut bytes = Vec::new();
    if input::mouse(button, action, (cell.1, cell.0), mods, modes, &mut bytes) {
        terminals.write_input(conversation, &bytes);
    }
    terminals.last_mouse_cell = Some(cell);
}

fn handle_wheel(
    ui: &Ui<'_>,
    terminals: &mut Terminals,
    conversation: Conversation,
    geom: &GridGeometry,
    dy: f32,
    reports: bool,
    pointer: Option<(f32, f32)>,
) {
    let lh = geom.line_height.max(1.0);
    let Some(alt) = terminals
        .active_tab(conversation)
        .map(|t| t.modes.has(Modes::ALT_SCREEN))
    else {
        return;
    };
    if !reports && !alt {
        if let Some(tab) = terminals.active_tab_mut(conversation) {
            let (position, _) = tab.scroll_position();
            tab.set_scroll_position(position + f64::from(dy / lh));
        }
        terminals.fetch_history(conversation);
        terminals.bump();
        return;
    }
    // A program that follows the mouse gets one report a notch and chooses the distance.
    let notch = if reports && ui.input().scroll_notches {
        3.
    } else {
        1.
    };
    let lines = if let Some(tab) = terminals.active_tab_mut(conversation) {
        tab.scroll_rest += dy / lh / notch;
        let whole = tab.scroll_rest.trunc();
        tab.scroll_rest -= whole;
        whole as isize
    } else {
        0
    };
    if lines == 0 {
        return;
    }
    let modes = terminals
        .active_tab(conversation)
        .map_or(Modes::default(), |t| t.modes);
    if reports {
        let button = if lines > 0 {
            Button::WheelUp
        } else {
            Button::WheelDown
        };
        if let Some(pos) = pointer {
            for _ in 0..lines.unsigned_abs().min(10) {
                report_mouse(
                    terminals,
                    conversation,
                    geom,
                    button,
                    MouseAction::Press,
                    pos,
                    ui.input().shift,
                );
            }
        }
    } else if modes.has(Modes::ALT_SCROLL) {
        let key = if lines > 0 {
            TermKey::Up
        } else {
            TermKey::Down
        };
        let mut bytes = Vec::new();
        for _ in 0..lines.unsigned_abs().min(10) {
            input::encode(key, TermMods::default(), modes, 0, &mut bytes);
        }
        terminals.write_input(conversation, &bytes);
    }
}

fn scroll_lines(terminals: &mut Terminals, conversation: Conversation, lines: isize) {
    if let Some(tab) = terminals.active_tab_mut(conversation) {
        tab.scroll = tab.scroll.saturating_add_signed(lines);
        tab.scroll_frac = 0.0;
        tab.clamp_scroll();
    }
    terminals.fetch_history(conversation);
    terminals.bump();
}
