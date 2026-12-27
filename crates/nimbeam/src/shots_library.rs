use crate::{
    shots::{audit, sample, shot, window_of},
    *,
};
use nimbeam_core::{Agent, Conversation, Member, Template, Theme};

fn library_sample(theme: Theme) -> State {
    let mut s = sample();
    s.settings.prefs.theme = theme;
    s.settings.instructions = "Answer in short sentences.\nRun the tests before you finish.".into();
    for (name, text) in [
        (
            "review",
            "Review the changes on this branch and list real problems first",
        ),
        (
            "explain",
            "Explain {input} in a few sentences and name the files that matter for it, with one example of how it is used",
        ),
    ] {
        s.settings.templates.push(Template {
            name: name.into(),
            text: text.into(),
        });
    }
    s
}

fn stored(n: u64, agent: Agent, title: &str, folder: &str) -> Conversation {
    Conversation {
        member: Member { agent, account: 0 },
        session: n.to_string(),
        title: title.into(),
        folder: folder.into(),
        at_ms: 1_798_300_000_000 - n * n * 5_000_000,
        ..Default::default()
    }
}

fn check(name: &str, s: State) {
    let mut h = window_of(s, 760., 460.);
    h.advance(std::time::Duration::from_millis(200));
    shot(&mut h, name);
    audit(&mut h);
}

#[test]
fn library_shots() {
    let mut s = library_sample(Theme::Light);
    s.show_section(Section::Prompts);
    s.update(Msg::Library(LibraryMsg::Edit("explain".into())));
    check("library-edit", s);

    let mut s = library_sample(Theme::Dark);
    s.update(Msg::Import(ImportMsg::Open));
    s.import.list = Some(vec![
        stored(1, Agent::Claude, "Fix the lamp", "/work/parser"),
        stored(4, Agent::Codex, "Paint the door", "/work/garden"),
    ]);
    s.update(Msg::Import(ImportMsg::Query(String::new())));
    s.import.problem = "The folder /work/garden no longer exists.".into();
    check("library-import", s);
}
