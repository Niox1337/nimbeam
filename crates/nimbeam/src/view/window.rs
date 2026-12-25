use super::{
    dock::dock,
    feed::{feed, status},
    pictures::picture_popup,
    question::question,
    review::{file_panel, remove_copy, restore_dialog, review},
    settings::{settings, settings_overlay, settings_side},
    theme::{Face, caption, ink},
    timeline::{sidebar, timeline_popup},
    widgets::*,
};
use crate::*;
use cpui::{Color, Key, KeyCode, Shortcut, Sizing, Ui};

/// Draws the whole window.
pub fn window(s: &mut State, ui: &mut Ui<'_>, scene: &mut Scene) {
    if let Some(terminals) = &mut scene.terminals {
        let gone = |id: &u64| s.stage.find(*id).is_none();
        for id in terminals
            .groups
            .keys()
            .copied()
            .filter(gone)
            .collect::<Vec<_>>()
        {
            terminals.close_conversation(id);
            s.terminals.remove(&id);
        }
        if terminals.visible().is_some() && (s.in_settings || terminals.visible() != s.current) {
            terminals.hide();
            terminals.grid_focused = false
        }
    }
    let typing = scene.terminals.as_ref().is_some_and(|t| t.grid_focused);
    keys(s, ui, typing);
    let paper = scene.look.color(PAPER);
    ui.stack().fill().bg(paper).children(|ui| {
        backdrop(ui, s, &scene.look);
        ui.row().fill().items_stretch().children(|ui| {
            if !s.timeline.hidden || s.in_settings {
                if s.in_settings {
                    settings_side(ui, s, &scene.look)
                } else {
                    sidebar(ui, s, &scene.look)
                }
                ui.row()
                    .w(1)
                    .h_fill()
                    .bg(scene.look.color(LINE))
                    .children(|_| {});
            }
            ui.column().fill().children(|ui| page(ui, s, scene));
        });
        if !s.in_settings && !s.notice.is_empty() {
            notice(ui, s, &scene.look)
        }
        let look = &scene.look;
        settings_overlay(ui, s, look);
        picture_popup(ui, s, look);
        timeline_popup(ui, s, look);
        if s.history.asking {
            restore_dialog(ui, s, look)
        }
        if s.git.confirm {
            remove_copy(ui, s, look)
        }
        if s.file.open() {
            file_panel(ui, s, look)
        }
        if let Some(repository) = &s.git.untrusted {
            trust_dialog(ui, s, look, repository)
        }
    });
}

fn page(ui: &mut Ui<'_>, s: &mut State, scene: &mut Scene) {
    if s.in_settings {
        settings(ui, s, &scene.look);
        return;
    }
    let Some(i) = s.at() else {
        ui.row()
            .w_fill()
            .h(52)
            .px(20)
            .justify_end()
            .items_center()
            .drag_window()
            .children(|ui| {
                if s.timeline.hidden {
                    settings_button(ui, s, &scene.look)
                }
            });
        welcome(ui, s, &scene.look);
        dock(ui, s, scene);
        return;
    };
    header(ui, s, i, &scene.look);
    let line = scene.look.color(LINE);
    ui.row().w_fill().h(1).bg(line).children(|_| {});
    ui.stack().fill().children(|ui| {
        ui.column().fill().children(|ui| {
            if s.review.open {
                review(ui, s, i, &scene.look)
            } else {
                feed(ui, s, i, scene)
            }
            status(ui, s, i, &scene.look)
        });
        if !s.review.open {
            find_bar(ui, s, &scene.look)
        }
        // The question lies over the transcript, so nothing moves when it comes and goes.
        let id = s.stage.threads[i].id;
        if s.stage.question(id).is_some() {
            ui.column()
                .absolute()
                .left(24)
                .right(24)
                .bottom(10)
                .items_center()
                .children(|ui| scene.feed.question = question(ui, s, id, &scene.look))
        }
    });
    dock(ui, s, scene);
    let (id, folder) = (s.stage.threads[i].id, s.stage.threads[i].folder.clone());
    shell(ui, s, id, &folder, scene)
}

/// The terminal of the open thread, under the prompt.
fn shell(ui: &mut Ui<'_>, s: &mut State, id: u64, folder: &str, scene: &mut Scene) {
    let Some(terminals) = &mut scene.terminals else {
        return;
    };
    match (s.terminals.contains(&id), terminals.is_open(id)) {
        (true, false) => terminals.open(id, folder.into()),
        (false, true) => {
            terminals.hide();
            terminals.grid_focused = false
        }
        _ => {}
    }
    let action = super::terminal::panel(ui, &scene.look, terminals, id);
    if s.terminals.contains(&id) && !terminals.is_open(id) {
        s.terminals.remove(&id);
        s.focus(Focus::Composer)
    }
    let file = action.open_file.map(|file| match file.line {
        Some(line) => format!("{}:{line}", file.path.display()),
        None => file.path.display().to_string(),
    });
    for link in action.open_url.into_iter().chain(file) {
        s.send(Msg::Read(Read::Open(Destination::Link(link))))
    }
}

fn keys(s: &State, ui: &mut Ui<'_>, terminal: bool) {
    let pressed: Vec<Shortcut> = ui.input().shortcuts.clone();
    for key in pressed {
        // Escape belongs to the open menu or field first.
        if key.key == Key::Escape.into() {
            continue;
        }
        // A focused terminal keeps its own keys and everything without the Command key.
        let own = matches!(key.key, KeyCode::Char('a' | 'c' | 'f' | 'k' | 'v'));
        let msg = window_keys(s, key)
            .filter(|msg| !terminal || matches!(msg, Msg::Terminal) || key.mods.cmd && !own);
        if let Some(msg) = msg
            && ui.shortcut_pressed(key)
        {
            s.send(msg)
        }
    }
}
/// Escape after every menu and field has had its turn.
pub fn escape(s: &State, ui: &mut Ui<'_>) {
    if ui.take_key(Key::Escape)
        && let Some(msg) = window_keys(s, Shortcut::new(Key::Escape))
    {
        s.send(msg)
    }
}

fn settings_button(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let r = icon_button(ui, look, "gearshape", "Settings");
    on(s, r, || Msg::Preference(Preference::Show(s.page.section)))
}

fn header(ui: &mut Ui<'_>, s: &State, i: usize, look: &Look) {
    let t = &s.stage.threads[i];
    let paper = sidebar_paper(s, look);
    let bar = ui.row().w_fill().h(52).px(20).gap(10).items_center();
    let bar = bar.bg(paper);
    bar.drag_window().children(|ui| {
        if s.timeline.hidden {
            ui.row().size(72, 1).children(|_| {});
        }
        ui.row()
            .w(Sizing::FILL)
            .gap(10)
            .items_center()
            .children(|ui| {
                caption(ui, look, &t.title, 13., Face::Semibold, INK);
                caption(ui, look, folder_name(t.home()), 12., Face::Regular, FAINT);
                if !s.reading.branch.is_empty() {
                    caption(ui, look, &s.reading.branch, 12., Face::Regular, FAINT);
                }
            });
        if s.timeline.hidden {
            settings_button(ui, s, look)
        }
        pages(ui, s, look);
        let r = toggle(ui, look, "folder", "Folder actions", s.reading.menu, SOFT);
        on(s, r, || Msg::Read(Read::Menu));
        if s.reading.menu {
            folder_menu(ui, s, look, r.rect())
        }
        if s.can_apply() && s.review.undo.is_some() {
            let r = icon_button(ui, look, "arrow.counterclockwise", "Undo reject");
            on(s, r, || Msg::UndoReject)
        }
        let open = s.terminals.contains(&t.id);
        let tone = if open { ACCENT } else { SOFT };
        let r = toggle(ui, look, "terminal", "Terminal", open, tone);
        on(s, r, || Msg::Terminal);
        let open = s.review.open;
        let tone = if open { ACCENT } else { SOFT };
        let r = toggle(ui, look, "plusminus", "Changes", open, tone);
        on(s, r, || Msg::Changes)
    });
}
fn pages(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let Some((label, msg)) = pages_button(&s.reading.pages) else {
        return;
    };
    let r = toggle(ui, look, "globe", &label, s.reading.pages.open, SOFT);
    on(s, r, || Msg::Read(msg));
    if s.reading.pages.open {
        let at = r.rect();
        let at = cpui::Rect::new(at.x + at.w - 260., at.y, 260., at.h);
        menu_at(ui, s, look, at, 260., |ui| {
            for (url, msg) in pages_menu(&s.reading.pages) {
                let r = ui.key(&url, |ui| menu_line(ui, look, "globe", &url, ""));
                on(s, r, || Msg::Read(msg))
            }
        })
    }
}
fn folder_menu(ui: &mut Ui<'_>, s: &State, look: &Look, at: cpui::Rect) {
    let editor = shortcut(s, "Open in editor");
    let at = cpui::Rect::new(at.x + at.w - 208., at.y, 208., at.h);
    menu_at(ui, s, look, at, 208., |ui| {
        for (mark, label, msg, keys) in [
            (
                "square.and.pencil",
                "Open in Editor",
                Read::Open(Destination::Editor),
                editor.as_str(),
            ),
            (
                "terminal",
                "Open in Terminal",
                Read::Open(Destination::Terminal),
                "",
            ),
            (
                "folder",
                "Reveal in Finder",
                Read::Open(Destination::Finder),
                "",
            ),
            ("doc.on.doc", "Copy path", Read::Path, ""),
        ] {
            let r = ui.key(label, |ui| menu_line(ui, look, mark, label, keys));
            on(s, r, || Msg::Read(msg))
        }
    })
}

fn welcome(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let alpha = arriving(ui);
    ui.column().fill().center().opacity(alpha).children(|ui| {
        let mut sheet = ui.column().items_center().gap(8);
        if let Some(paper) = picture_paper(s, look) {
            sheet = sheet.bg(paper).rounded(12).p(14)
        }
        sheet.children(|ui| {
            match s.pictures.image(PictureUse::Welcome) {
                Some(image) => {
                    ui.image(image).size(200, 80).alt(NAME);
                }
                None => {
                    ink(ui, look, NAME, 34., Face::Regular, INK, false)
                        .font_weight(cpui::FontWeight::LIGHT);
                }
            }
            let own = s.settings.pictures.welcome_text.as_str();
            let own = &own[..own.floor_char_boundary(own.len().min(1024))];
            let text = if own.is_empty() { TAGLINE } else { own };
            ink(ui, look, text, 14., Face::Regular, FAINT, false);
        });
    });
}

/// Lies over the content, so nothing moves when it comes and goes.
fn notice(ui: &mut Ui<'_>, s: &State, look: &Look) {
    let side = if s.timeline.hidden { 0. } else { look.side };
    ui.row()
        .absolute()
        .top(56)
        .left(side + 24.)
        .right(24)
        .justify_center()
        .children(|ui| {
            let alpha = arriving(ui);
            ui.column()
                .max_w(480)
                .px(12)
                .py(8)
                .rounded(look.radius(10.))
                .border(1, look.color(LINE))
                .bg(look.color(PAPER))
                .shadow(12, 3, Color::hex(0).alpha(0.12))
                .opacity(alpha)
                .children(|ui| {
                    ink(ui, look, &s.notice, 13., Face::Regular, INK, false);
                })
        });
}

/// The search in the open thread, and the way back to its end.
fn find_bar(ui: &mut Ui<'_>, s: &State, look: &Look) {
    if s.reading.above {
        ui.row()
            .absolute()
            .left(0)
            .right(0)
            .bottom(36)
            .center()
            .children(|ui| {
                let r = panel(ui, look)
                    .children(|ui| icon_button(ui, look, "arrow.down", "Jump to end"));
                on(s, r, || Msg::Read(Read::End))
            });
    }
    let f = &s.reading.search;
    if !f.open {
        return;
    }
    ui.row().absolute().top(6).right(14).children(|ui| {
        panel(ui, look)
            .flex_row()
            .items_center()
            .w(332)
            .pl(12)
            .children(|ui| {
                let r = field(ui, look, "Find in thread", &f.field, |text| {
                    s.send(Msg::Read(Read::Query(text)))
                });
                claim(ui, s, &r, Focus::Menu("find"));
                if r.focused() {
                    for (id, back) in [("field_confirm", false), ("field_previous", true)] {
                        if pressed(ui, s, id) {
                            s.send(Msg::Read(Read::Move(back)))
                        }
                    }
                }
                let count = match (f.field.is_empty(), f.count) {
                    (true, _) => String::new(),
                    (_, 0) => "0 of 0".into(),
                    (_, n) => format!("{} of {n}", f.current + 1),
                };
                caption(ui, look, &count, 12., Face::Regular, SOFT);
                let r = icon_button(ui, look, "chevron.up", "Previous match");
                on(s, r, || Msg::Read(Read::Move(true)));
                let r = icon_button(ui, look, "chevron.down", "Next match");
                on(s, r, || Msg::Read(Read::Move(false)));
                let r = icon_button(ui, look, "xmark", "Close find");
                on(s, r, || Msg::Read(Read::Close))
            });
    });
}

/// Lists the programs a repository starts by itself and asks whether to trust them.
fn trust_dialog(ui: &mut Ui<'_>, s: &State, look: &Look, repository: &nimbeam_core::Untrusted) {
    let (w, h) = ui.window_size();
    let width = 480f32.min(w - 24.);
    beside(ui, s);
    popup(ui, look, (w - width) / 2., h / 4., width, false, |ui| {
        ui.column().w_fill().p(12).gap(10).children(|ui| {
            caption(
                ui,
                look,
                &format!("Trust {}?", folder_name(&repository.root)),
                14.,
                Face::Semibold,
                INK,
            );
            ink(
                ui,
                look,
                "Its settings or hooks start programs during Git operations:",
                13.,
                Face::Regular,
                SOFT,
                false,
            )
            .w_fill();
            ui.scroll()
                .w_fill()
                .h(Sizing::Fit)
                .max_h((h / 3.).max(60.))
                .children(|ui| {
                    ui.column().w_fill().gap(4).children(|ui| {
                        for item in &repository.items {
                            ink(ui, look, item, 12., Face::Mono, INK, false).w_fill();
                        }
                    });
                });
            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                on(s, chip(ui, look, "Cancel", |_| {}), || Msg::Dismiss);
                on(s, chip(ui, look, "Trust", |_| {}), || {
                    Msg::Git(GitMsg::Trust)
                });
            });
        });
    });
}
