use super::*;
pub enum CommandMsg {
    Run(String),
    Thread(u64, String),
}
pub struct Action {
    pub title: String,
    pub mark: &'static str,
    pub msg: Msg,
}
pub fn actions(s: &State) -> Vec<Action> {
    let mut items = Vec::new();
    let mut add = |title: &str, mark, msg| {
        items.push(Action {
            title: title.into(),
            mark,
            msg,
        })
    };
    add("New thread", "square.and.pencil", Msg::New);
    if !s.stage.questions.is_empty() {
        add(
            "Next question",
            "pause.circle",
            Msg::Timeline(TimelineMsg::Question),
        )
    }
    if !s.import_agents().is_empty() {
        add(
            "Import conversation",
            "square.and.arrow.down",
            Msg::Import(ImportMsg::Open),
        )
    }
    if !s.in_settings && s.current.is_none() {
        add("Open folder over SSH", "server", Msg::Host(HostMsg::Open))
    }
    if !s.in_settings {
        if !s.composer.field.trim().is_empty() {
            add(
                "Save as prompt",
                "bookmark",
                Msg::Library(LibraryMsg::Add(s.composer.field.clone())),
            )
        }
        add(
            "Settings",
            "gearshape",
            Msg::Preference(Preference::Show(s.page.section)),
        );
        if let Some(i) = s.at() {
            thread_actions(s, i, &mut add)
        }
        let folder = s
            .at()
            .map_or(s.setup.folder.as_str(), |i| s.stage.threads[i].home());
        if !folder.is_empty() {
            add(
                "Project settings",
                "gearshape",
                Msg::Project(ProjectMsg::Open(folder.into())),
            )
        }
        if s.stage.available.contains(&s.setup.lead()) && has_models(s) && !s.models.open {
            add(
                "Model and effort",
                "slider.horizontal.3",
                Msg::Model(ModelMsg::Open),
            )
        }
        add(
            "Show or hide sidebar",
            "sidebar.left",
            Msg::Timeline(TimelineMsg::Hide),
        );
        if s.current.is_some() {
            add("Show or hide terminal", "terminal", Msg::Terminal)
        }
        add("Orchestra", "orchestra", Msg::Orchestra(!s.setup.orchestra))
    }
    for section in SECTIONS {
        if s.in_settings && s.page.section == section {
            continue;
        }
        let msg = Msg::Preference(Preference::Show(section));
        let settings = if section.is_page() { "" } else { "Settings / " };
        add(
            &format!("{settings}{}", section.label()),
            section.icon(),
            msg,
        )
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
        let mut title = format!("Run {name}");
        if commands.iter().any(|o| command_name(o) == name && o != c) {
            title += &format!(", {}", c.command)
        }
        let run = Msg::Project(ProjectMsg::Run(t.id, c.clone()));
        add(&title, "play.fill", run)
    }
    add("Changes", "plusminus", Msg::Changes);
    add(
        "Jump to prompt",
        "arrow.turn.down.right",
        Msg::Timeline(TimelineMsg::Prompts),
    );
    if !s.review.open {
        add("Find in thread", "magnifyingglass", Msg::Read(Read::Find))
    }
    if !t.folder.is_empty() {
        add(
            "Open in editor",
            "square.and.pencil",
            Msg::Read(Read::Open(Destination::Editor)),
        );
        add(
            "Open in Terminal",
            "terminal",
            Msg::Read(Read::Open(Destination::Terminal)),
        );
        add(
            crate::REVEAL,
            "folder",
            Msg::Read(Read::Open(Destination::Finder)),
        );
        add(
            "Create pull request",
            "arrow.triangle.merge",
            Msg::Pull(PullMsg::New),
        )
    }
    add("Fork", "arrow.triangle.branch", Msg::Fork(t.id, None));
    if !s.stage.busy(t.id) && s.git.thread != Some(t.id) {
        add("Archive thread", "archivebox", Msg::Archive(t.id))
    }
    if !s.timeline.hidden && timeline(s).contains(&i) {
        add("Rename", "pencil", Msg::Timeline(TimelineMsg::Rename))
    }
    add(
        if t.pinned { "Unpin" } else { "Pin" },
        if t.pinned { "pin.slash" } else { "pin" },
        Msg::Timeline(TimelineMsg::Pin),
    );
    add(
        "Export",
        "square.and.arrow.up",
        Msg::Timeline(TimelineMsg::Export),
    )
}
pub fn update_commands(s: &mut State, msg: CommandMsg) {
    if !s.timeline.search.open {
        return;
    }
    let title = match msg {
        CommandMsg::Run(n) => n,
        CommandMsg::Thread(id, n) if s.current == Some(id) => n,
        _ => return,
    };
    if let Some(item) = actions(s).into_iter().find(|item| item.title == title) {
        s.timeline.close();
        if matches!(
            item.msg,
            Msg::Timeline(TimelineMsg::Pin | TimelineMsg::Rename | TimelineMsg::Export)
        ) {
            s.timeline.menu = s.current
        }
        s.update(item.msg)
    }
}
