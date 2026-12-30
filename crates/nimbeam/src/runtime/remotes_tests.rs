use super::*;
use crate::{Msg, PhonesMsg, RemotesMsg, State, now_ns};
use std::{sync::Arc, thread::sleep, time::Duration};

/// A computer with its data in a folder of its own.
struct Desk {
    s: State,
    phones: PhoneWork,
    remotes: RemoteWork,
}

impl Desk {
    fn open(data: &str) -> Self {
        let mut s = crate::state::test_helper::sample();
        s.page.data = data.into();
        s.settings.prefs.phones = std::fs::exists(format!("{data}/phones.json")).unwrap();
        Self {
            s,
            phones: PhoneWork::default(),
            remotes: RemoteWork::default(),
        }
    }

    fn tick(&mut self) {
        let notify: Notify = Arc::new(|| {});
        self.phones.tick(&mut self.s, "", now_ns(), &notify);
        self.remotes.tick(&mut self.s, now_ns(), &notify);
    }
}

fn until(what: &str, own: &mut Desk, other: &mut Desk, done: impl Fn(&Desk, &Desk) -> bool) {
    for _ in 0..500 {
        own.tick();
        other.tick();
        if done(own, other) {
            return;
        }
        sleep(Duration::from_millis(10))
    }
    panic!("{what}: {}", own.s.remotes.problem)
}

#[test]
fn files_with_keys_that_cannot_be_read_are_never_replaced() {
    let dir = std::env::temp_dir().join(format!("nimbeam-unread-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = ["phones.json", "computers.json"].map(|name| dir.join(name));
    for file in &files {
        std::fs::write(file, "{").unwrap()
    }
    let mut desk = Desk::open(dir.to_str().unwrap());
    desk.s.remotes.adding = Some(String::new());
    desk.s.remotes.invitation = Some(nimbeam_link::Invitation {
        computer: [7; 32],
        secret: [7; 16],
        addresses: vec![],
    });
    desk.tick();
    assert!(desk.s.remotes.problem.contains("computers.json"));
    desk.s.remotes.changed = true;
    desk.remotes.save(&mut desk.s);
    for file in &files {
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{")
    }
    std::fs::remove_dir_all(dir).unwrap()
}

#[test]
fn a_paired_computer_stays_paired_until_the_other_one_removes_it() {
    let dir = std::env::temp_dir().join(format!("nimbeam-remotes-{}", std::process::id()));
    let folder = |name: &str| {
        let dir = dir.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_str().unwrap().to_owned()
    };
    let (here, there) = (folder("here"), folder("there"));
    let key = nimbeam_link::Identity::new().unwrap().text();
    let kept = serde_json::json!({ "key": key, "port": 0 }).to_string();
    std::fs::write(format!("{there}/phones.json"), kept).unwrap();
    let (mut own, mut other) = (Desk::open(&here), Desk::open(&there));
    other.s.update(Msg::Phones(PhonesMsg::Add));
    until("invite", &mut own, &mut other, |_, o| {
        !o.s.phones.link.is_empty() || !o.s.phones.problem.is_empty()
    });
    own.s.update(Msg::Remotes(RemotesMsg::Add));
    let link = other.s.phones.link.clone();
    own.s.update(Msg::Remotes(RemotesMsg::Link(link)));
    own.s.update(Msg::Remotes(RemotesMsg::Pair));
    until("pair", &mut own, &mut other, |own, _| {
        own.s.remotes.list.len() == 1
    });
    assert!(own.s.remotes.adding.is_none());
    let phone = &other.s.phones.list[0];
    assert_eq!(phone.kind, "desktop");
    let draft = own.s.remotes.list[0]
        .session
        .drafts
        .entry(None)
        .or_default();
    draft.text = "Later".into();
    own.remotes.save(&mut own.s);
    drop((own, other));

    let (mut own, mut other) = (Desk::open(&here), Desk::open(&there));
    until("connect", &mut own, &mut other, |own, _| {
        let list = &own.s.remotes.list;
        list.first().is_some_and(|r| !r.session.rows.is_empty())
    });
    let session = &own.s.remotes.list[0].session;
    assert_eq!(session.drafts[&None].text, "Later");

    // The computer is paired again while it is listed.
    let old = own.s.remotes.list[0].key.clone();
    other.s.update(Msg::Phones(PhonesMsg::Add));
    until("invite again", &mut own, &mut other, |_, o| {
        !o.s.phones.link.is_empty()
    });
    own.s.update(Msg::Remotes(RemotesMsg::Add));
    let link = other.s.phones.link.clone();
    own.s.update(Msg::Remotes(RemotesMsg::Link(link)));
    own.s.update(Msg::Remotes(RemotesMsg::Pair));
    until("pair again", &mut own, &mut other, |own, _| {
        own.s.remotes.list[0].key != old
    });
    let list = &own.s.remotes.list;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].session.drafts[&None].text, "Later");
    let key = other.s.phones.list.last().unwrap().key.clone();
    other.s.phones.removed.push(key);
    until("remove", &mut own, &mut other, |own, _| {
        own.s.remotes.list.is_empty()
    });
    assert!(own.s.notice.contains("no longer"));
    std::fs::remove_dir_all(dir).unwrap()
}
