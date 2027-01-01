use super::*;
use crate::{Msg, PairedPhone, PhonesMsg, State};
use nimbeam_core::{Ask, Event, Outcome as End, Seat};
use nimbeam_link::*;

struct Desk {
    s: State,
    work: PhoneWork,
    offer: Offer,
}

impl Desk {
    fn new() -> Self {
        let mut s = crate::state::test_helper::sample();
        s.phones.list.push(PairedPhone {
            key: "phone".into(),
            ..PairedPhone::default()
        });
        let setup = Setup {
            agent: s.setup.lead().key().to_string(),
            folder: s.setup.folder.clone(),
            ..Setup::default()
        };
        let offer = Offer {
            projects: vec![Project {
                folder: setup.folder.clone(),
                setup: setup.clone(),
                ..Project::default()
            }],
            agents: vec![Agent {
                id: setup.agent,
                modes: vec![Mode::Ask],
                ..Agent::default()
            }],
            ..Offer::default()
        };
        Self {
            s,
            work: PhoneWork::default(),
            offer,
        }
    }

    fn call(&mut self, id: &str, action: Option<Action>) -> Option<Outcome> {
        let notify: Notify = std::sync::Arc::new(|| {});
        self.work.action(
            &mut self.s,
            phones::Call {
                phone: "phone",
                id,
                dir: "",
                offer: &self.offer,
                notify: &notify,
            },
            action,
        )
    }

    fn act(&mut self, id: &str, action: Action) -> Outcome {
        self.call(id, Some(action)).unwrap()
    }

    fn card(&mut self) -> Card {
        let row = self.work.rows(&self.s).remove(0);
        let Some(Some(Update::Page {
            ask: Some(card), ..
        })) = self
            .work
            .page(&mut self.s, "", 7, 20, &mut phones::Page::default())
        else {
            panic!("missing request")
        };
        assert_eq!(row.ask.as_deref(), Some(card.as_ref()));
        *card
    }
    fn allow(&mut self, id: &str, card: &Card) -> Outcome {
        self.act(
            id,
            Action::Answer {
                ask: card.ask.clone(),
                seen: card.seen.clone(),
                reply: Reply::Allow,
            },
        )
    }

    fn ask(&mut self, detail: &str) -> Card {
        let ask = Ask {
            id: "1".into(),
            tool: "Run".into(),
            detail: detail.into(),
            ..Ask::default()
        };
        self.s.stage.hear(SEAT, Event::Ask(ask));
        self.card()
    }
}

const SEAT: Seat = Seat {
    thread: 7,
    part: None,
    agent: nimbeam_core::Agent::Claude,
    account: 0,
};

#[test]
fn an_answer_from_a_phone_reaches_only_the_request_it_was_given_to() {
    let mut desk = Desk::new();
    desk.s.stage.live.push(SEAT);
    desk.s.stage.began_ns.insert(7, 5);
    // The request changes while the user reads it.
    let old = desk.ask("rm a");
    desk.s.stage.questions[0].ask.detail = "rm -r a".into();
    assert_eq!(desk.allow("1", &old), Outcome::Changed);
    assert!(desk.s.stage.deliveries.is_empty());

    // It is answered once, also when the phone sends the answer twice.
    let new = desk.card();
    assert_ne!(new.seen, old.seen);
    assert_eq!(desk.allow("2", &new), Outcome::Done);
    assert_eq!(desk.allow("2", &new), Outcome::Done);
    assert_eq!(desk.s.stage.deliveries.len(), 1);

    // The agent starts again and its requests have the same names as before.
    let run = desk.work.rows(&desk.s)[0].run.clone();
    desk.s.stage.ended(SEAT, End::Stopped);
    desk.s.stage.live.push(SEAT);
    desk.s.stage.began_ns.insert(7, 6);
    let next = desk.ask("rm -r a");
    assert_eq!(desk.allow("3", &new), Outcome::Gone);

    // What counts for good is allowed on the computer only.
    desk.s.stage.questions[0].ask.lasting = true;
    let earlier = next;
    let next = desk.card();
    assert_ne!(earlier.seen, next.seen);
    assert!(next.choices.iter().all(|choice| !choice.main));
    let refused = desk.allow("7", &next);
    assert!(matches!(refused, Outcome::Refused(_)) && desk.s.stage.deliveries.len() == 1);
    let stop = |run: &str| Action::Stop {
        thread: 7,
        run: run.into(),
    };
    assert_eq!(desk.act("4", stop(&run)), Outcome::Gone);
    assert!(desk.s.stage.stops.is_empty() && desk.s.stage.question(7).is_some());
    let run = desk.work.rows(&desk.s)[0].run.clone();
    assert_eq!(desk.act("5", stop(&run)), Outcome::Done);
    assert_eq!(desk.s.stage.stops, [7]);

    // A removed phone can no longer answer.
    desk.s
        .update(Msg::Phones(PhonesMsg::Remove("phone".into())));
    let action = Action::Answer {
        ask: next.ask,
        seen: next.seen,
        reply: Reply::Allow,
    };
    assert_eq!(desk.call("6", Some(action)), None);
    assert_eq!(desk.s.stage.deliveries.len(), 1);
}

#[test]
fn a_phone_sees_the_time_limit_and_only_the_output_name_and_size() {
    let mut d = Desk::new();
    d.s.stage.threads[0].entries[0]
        .outputs
        .push(nimbeam_core::Output {
            path: "reports/budget.pdf".into(),
            size: 4100,
        });
    d.s.unread.insert(7, nimbeam_core::News::Limit);
    assert_eq!(d.work.rows(&d.s)[0].activity, "Stopped at the time limit");
    let Some(Some(Update::Page { blocks, .. })) =
        d.work
            .page(&mut d.s, "", 7, 20, &mut phones::Page::default())
    else {
        panic!()
    };
    assert_eq!(
        blocks.last(),
        Some(&Block::line(Kind::Media, "budget.pdf · 5 KB"))
    );
}

#[test]
fn a_phone_cannot_enable_bypass_or_start_outside_the_offer() {
    let mut d = Desk::new();
    crate::allow_bypass(&mut d.s, true);
    d.s.settings.prefs.mode = nimbeam_core::Mode::Bypass;
    let defaults = |s: &State| {
        phones::offer::defaults(s, &s.setup.folder, Some(s.setup.lead()), &d.offer.agents)
    };
    assert_eq!(defaults(&d.s).mode, Mode::Ask);
    d.s.settings.prefs.mode = nimbeam_core::Mode::Auto;
    d.s.settings.set_project(nimbeam_core::Project {
        folder: d.s.setup.folder.clone(),
        mode: Some(nimbeam_core::Mode::Bypass),
        ..Default::default()
    });
    let mut setup = defaults(&d.s);
    assert_eq!(setup.mode, Mode::Ask);
    let start = |setup| Action::Start {
        text: "Run".into(),
        files: vec![],
        setup,
        copy: false,
    };
    setup.mode = Mode::Bypass;
    assert!(matches!(
        d.act("1", start(setup.clone())),
        Outcome::Refused(_)
    ));
    assert!(matches!(
        d.act(
            "2",
            Action::Choose {
                thread: 7,
                setup: setup.clone()
            }
        ),
        Outcome::Refused(_)
    ));
    setup.mode = Mode::Ask;
    setup.folder = "/other".into();
    assert!(matches!(d.act("3", start(setup)), Outcome::Refused(_)));
    assert_eq!(d.s.stage.threads.len(), 1);
    assert!(d.s.stage.jobs.is_empty());
    // The next prompt from the computer runs with the access that the phone has chosen.
    d.s.stage.threads[0].mode = nimbeam_core::Mode::Bypass;
    d.s.setup.mode = nimbeam_core::Mode::Bypass;
    let mut setup = d.offer.projects[0].setup.clone();
    setup.mode = Mode::Bypass;
    assert!(matches!(
        d.act(
            "7",
            Action::Choose {
                thread: 7,
                setup: setup.clone()
            }
        ),
        Outcome::Refused(_)
    ));
    setup.mode = Mode::Ask;
    assert_eq!(
        d.act("5", Action::Choose { thread: 7, setup }),
        Outcome::Done
    );
    assert_eq!(d.s.setup.mode, nimbeam_core::Mode::Ask);
    d.s.stage.threads[0].mode = nimbeam_core::Mode::Bypass;
    let Outcome::Opened(id) = d.act("6", Action::Fork { thread: 7 }) else {
        panic!()
    };
    assert_eq!(
        d.s.stage.threads[d.s.stage.find(id).unwrap()].mode,
        nimbeam_core::Mode::Ask
    );
    let send = Action::Send {
        thread: 7,
        text: "Run".into(),
        files: vec![],
    };
    assert_eq!(d.act("4", send), Outcome::Done);
    assert_eq!(d.s.stage.jobs[0].mode, nimbeam_core::Mode::Bypass);
}

#[test]
fn a_phone_chooses_only_folders_and_agents_of_this_computer() {
    let mut d = Desk::new();
    d.s.settings.prefs.phones_choose = true;
    let host = nimbeam_core::Target::new("ada@host").unwrap();
    let far = nimbeam_core::remote_folder(&host, "/srv/app");
    for (i, folder) in ["", "app", "../app", &far].into_iter().enumerate() {
        let folder = folder.to_owned();
        let outcome = d.act(&format!("f{i}"), Action::Open { folder });
        assert!(matches!(outcome, Outcome::Refused(_)));
    }
    assert!(d.s.phones.folders.is_empty());
    let folder = std::env::temp_dir().to_string_lossy().into_owned();
    let open = Action::Open { folder };
    d.s.settings.prefs.phones_choose = false;
    assert!(matches!(d.act("off", open.clone()), Outcome::Refused(_)));
    d.s.settings.prefs.phones_choose = true;
    assert_eq!(d.act("on", open), Outcome::Done);
    let agent = nimbeam_core::Agent::Codex;
    d.s.installed = vec![agent];
    d.s.settings.turn(agent, false);
    let member = d.s.settings.members(agent)[0].key();
    let key = member.to_string();
    let turn = |agent: &str| Action::Use {
        agent: agent.into(),
    };
    d.s.stage.signed.insert(member, false);
    assert_eq!(d.act("1", turn(&key)), Outcome::Gone);
    d.s.stage.signed.remove(&member);
    assert_eq!(d.act("2", turn(&key)), Outcome::Done);
    assert!(d.s.settings.uses(agent) && d.s.save_settings);
}

#[test]
#[ignore = "writes the page that the relay serves"]
fn relay_page() {
    let dist = concat!(env!("CARGO_MANIFEST_DIR"), "/../../relay/dist");
    std::fs::create_dir_all(dist).unwrap();
    std::fs::write(
        format!("{dist}/index.html"),
        nimbeam_style::phone_page(true),
    )
    .unwrap();
    for name in ["icon.png", "apple-touch-icon.png", "favicon.ico"] {
        std::fs::write(format!("{dist}/{name}"), nimbeam_style::PHONE_ICON).unwrap()
    }
    let headers = "/*\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: no-referrer\n  Strict-Transport-Security: max-age=31536000\n";
    std::fs::write(format!("{dist}/_headers"), headers).unwrap()
}

#[test]
fn phone_project_changes_preserve_other_edits() {
    use ProjectChange::*;
    let mut d = Desk::new();
    let change = |change| Action::Project {
        folder: "/work".into(),
        change,
    };
    assert_eq!(d.act("a", change(Add("Ship".into()))), Outcome::Done);
    let row = RoadmapItem {
        text: "Ship".into(),
        done: false,
    };
    let p = &mut d.s.settings.projects[0];
    p.description = "Updated".into();
    p.start.push("private".into());
    p.icon = "/private/icon".into();
    p.roadmap.push(nimbeam_core::RoadmapRow {
        text: "Build".into(),
        done: true,
    });
    let projects = phones::projects::list(&d.s);
    assert_eq!(projects[0].chats[0].thread, 7);
    assert!(
        !serde_json::to_string(&projects)
            .unwrap()
            .contains("private")
    );
    assert_eq!(
        d.act(
            "b",
            change(Description {
                before: String::new(),
                text: "Old".into()
            })
        ),
        Outcome::Changed
    );
    assert_eq!(d.act("c", change(Tick(row.clone()))), Outcome::Done);
    assert_eq!(d.act("d", change(Remove(row.clone()))), Outcome::Changed);
    let row = RoadmapItem { done: true, ..row };
    assert_eq!(
        d.act(
            "e",
            change(Rename {
                row: row.clone(),
                text: "Publish".into()
            })
        ),
        Outcome::Done
    );
    assert_eq!(d.act("f", change(Tick(row))), Outcome::Changed);
    assert_eq!(d.act("g", change(Add(" Build ".into()))), Outcome::Changed);
    assert_eq!(
        d.act(
            "h",
            Action::Project {
                folder: "/other".into(),
                change: Add("Test".into())
            }
        ),
        Outcome::Changed
    );
    let p = &d.s.settings.projects[0];
    assert_eq!(p.description, "Updated");
    assert_eq!(p.roadmap[0].text, "Publish");
    assert!(p.roadmap[0].done && p.roadmap[1].done);
    assert_eq!(p.roadmap.len(), 2);
    assert_eq!(d.s.settings.projects.len(), 1);
    assert!(d.s.project.page.play.is_none());
}
