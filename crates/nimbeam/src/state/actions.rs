use super::*;
pub enum CommandMsg {
    Run(String),
    Thread(u64, String),
}
pub struct Action {
    /// The English title.
    pub name: String,
    pub title: String,
    pub mark: &'static str,
    pub msg: Msg,
}
pub fn actions(s: &State) -> Vec<Action> {
    let mut items = Vec::new();
    let mut add = |name: &str, mark, msg| {
        items.push(Action {
            name: name.into(),
            title: tr(name).into(),
            mark,
            msg,
        })
    };
    add(mark!("New thread"), "square.and.pencil", Msg::New);
    if !s.stage.questions.is_empty() {
        add(
            mark!("Next question"),
            "pause.circle",
            Msg::Timeline(TimelineMsg::Question),
        )
    }
    if !s.import_agents().is_empty() {
        add(
            mark!("Import conversation"),
            "square.and.arrow.down",
            Msg::Import(ImportMsg::Open),
        )
    }
    if !s.in_settings && s.current.is_none() {
        add(FAR_FOLDER, "server", Msg::Host(HostMsg::Open))
    }
    if !s.in_settings {
        if !s.composer.field.trim().is_empty() {
            add(
                mark!("Save as prompt"),
                "bookmark",
                Msg::Library(LibraryMsg::Add(s.composer.field.clone())),
            )
        }
        add(
            mark!("Settings"),
            "gearshape",
            Msg::Preference(Preference::Show(s.settings_section())),
        );
        if let Some(i) = s.at() {
            thread_actions(s, i, &mut add)
        }
        let folder = s
            .at()
            .map_or(s.setup.folder.as_str(), |i| s.stage.threads[i].home());
        if !folder.is_empty() && !s.settings.project_hidden(folder) {
            add(
                mark!("Project settings"),
                "gearshape",
                Msg::Project(ProjectMsg::Open(folder.into())),
            )
        }
        if s.stage.available.contains(&s.setup.lead()) && has_models(s) && !s.models.open {
            add(
                mark!("Model and effort"),
                "slider.horizontal.3",
                Msg::Model(ModelMsg::Open),
            )
        }
        add(
            mark!("Show or hide sidebar"),
            "sidebar.left",
            Msg::Timeline(TimelineMsg::Hide),
        );
        if s.current.is_some() {
            add(mark!("Show or hide terminal"), "terminal", Msg::Terminal)
        }
        add(
            mark!("Orchestra"),
            "orchestra",
            Msg::Orchestra(!s.setup.orchestra),
        )
    }
    for section in SECTIONS {
        if s.in_settings && s.page.section == section {
            continue;
        }
        let msg = Msg::Preference(Preference::Show(section));
        let label = section.label();
        let (name, title) = if section.is_page() {
            (label.into(), section.title().into())
        } else {
            (
                format!("Settings / {label}"),
                t!("Settings / {section}", section = section.title()),
            )
        };
        items.push(Action {
            name,
            title,
            mark: section.icon(),
            msg,
        })
    }
    if s.remote().is_some() {
        items.retain(|item| reaches_remote(&item.msg) || matches!(item.msg, Msg::Import(_)))
    }
    items
}
fn thread_actions(s: &State, i: usize, add: &mut impl FnMut(&str, &'static str, Msg)) {
    let t = &s.stage.threads[i];
    let commands = s
        .settings
        .project(t.home())
        .map_or(&[][..], |p| &p.commands);
    for c in commands {
        let name = command_name(c);
        let title = if commands.iter().any(|o| command_name(o) == name && o != c) {
            t!("Run {name}, {command}", name, command = c.command)
        } else {
            t!("Run {name}", name)
        };
        let run = Msg::Project(ProjectMsg::Run(t.id, c.clone()));
        add(&title, "play.fill", run)
    }
    if let Some((id, command)) = pi_config(s) {
        let name = t!("Run {name}", name = command.command);
        add(
            &name,
            "terminal",
            Msg::Project(ProjectMsg::Run(id, command)),
        )
    }
    add(mark!("Changes"), "plusminus", Msg::Changes);
    add(
        mark!("Jump to prompt"),
        "arrow.turn.down.right",
        Msg::Timeline(TimelineMsg::Prompts),
    );
    if !s.review.open {
        add(
            mark!("Find in thread"),
            "magnifyingglass",
            Msg::Read(Read::Find),
        )
    }
    if !t.folder.is_empty() {
        if !s.settings.prefs.editor.is_empty() {
            add(
                mark!("Open in editor"),
                "square.and.pencil",
                Msg::Read(Read::Open(Destination::Editor)),
            )
        }
        add(
            mark!("Open in Terminal"),
            "terminal",
            Msg::Read(Read::Open(Destination::Terminal)),
        );
        add(
            crate::REVEAL,
            "folder",
            Msg::Read(Read::Open(Destination::Finder)),
        );
        add(
            mark!("Create pull request"),
            "arrow.triangle.merge",
            Msg::Pull(PullMsg::New),
        )
    }
    add(
        mark!("Fork"),
        "arrow.triangle.branch",
        Msg::Fork(t.id, None),
    );
    add(
        mark!("Fork into own copy"),
        "square.on.square",
        Msg::ForkApart(t.id),
    );
    if !s.stage.busy(t.id) && s.git.thread != Some(t.id) {
        add(mark!("Archive thread"), "archivebox", Msg::Archive(t.id))
    }
    if timeline(s).contains(&i) {
        add(
            mark!("Rename"),
            "pencil",
            Msg::Timeline(TimelineMsg::Rename),
        )
    }
    add(
        if t.pinned {
            mark!("Unpin")
        } else {
            mark!("Pin")
        },
        if t.pinned { "pin.slash" } else { "pin" },
        Msg::Timeline(TimelineMsg::Pin),
    );
    add(
        mark!("Export"),
        "square.and.arrow.up",
        Msg::Timeline(TimelineMsg::Export),
    )
}
pub fn update_commands(s: &mut State, msg: CommandMsg) {
    if !s.timeline.search.open {
        return;
    }
    let name = match msg {
        CommandMsg::Run(n) => n,
        CommandMsg::Thread(id, n) if s.current == Some(id) => n,
        _ => return,
    };
    if let Some(item) = actions(s).into_iter().find(|item| item.name == name) {
        s.timeline.close();
        s.focus(Focus::Composer);
        if matches!(
            item.msg,
            Msg::Timeline(TimelineMsg::Pin | TimelineMsg::Rename | TimelineMsg::Export)
        ) {
            s.timeline.menu = s.current;
            s.update(item.msg)
        } else {
            s.send(item.msg)
        }
    }
}
