use nimbeam_link::*;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn wait<T>(mut find: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = find() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "nothing came");
        std::thread::sleep(Duration::from_millis(5))
    }
}

fn phone(own: &Identity, target: Target) -> Phone {
    let name = Known {
        name: "Pixel".into(),
        kind: "android".into(),
    };
    Phone::start(own.clone(), target, name, Arc::new(|| {})).unwrap()
}

fn joined(server: &Server) -> (Link, bool) {
    wait(|| match server.event()? {
        Event::Joined { link, paired, .. } => Some((link, paired)),
        _ => None,
    })
}

fn is_removed(event: ClientEvent) -> bool {
    matches!(event, ClientEvent::Update(update) if *update == Update::Removed)
}

#[test]
fn an_invitation_pairs_one_phone_and_a_removed_phone_stays_out() {
    let (computer, own, stranger) = (
        Identity::new().unwrap(),
        Identity::new().unwrap(),
        Identity::new().unwrap(),
    );
    let page: (&'static [u8], &'static [u8]) = (b"page", b"icon");
    let server = Server::start(computer, [], 0, page, Arc::new(|| {})).unwrap();
    let here = vec!["127.0.0.1:1".into(), format!("127.0.0.1:{}", server.port)];
    let invitation = server.invite(here, Duration::from_secs(60)).unwrap();
    let invitation = Invitation::parse(&invitation.link()).unwrap();

    // Connections that say nothing do not keep a phone out.
    let _silent: Vec<_> = (0..40)
        .map(|_| std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap())
        .collect();
    let first = phone(&own, invitation.clone().into());
    let (link, paired) = joined(&server);
    assert!(paired && link.key == own.public);

    // A message larger than a packet arrives whole.
    let long = Block::line(Kind::Text, "x".repeat(200_000));
    let page = Update::Page {
        thread: 1,
        keep: 0,
        blocks: vec![long],
        more: false,
        queue: vec![],
        ask: None,
        setup: Setup::default(),
        context: None,
    };
    link.send(&page);
    let update = wait(|| match first.event()? {
        ClientEvent::Update(update) => Some(update),
        _ => None,
    });
    assert!(*update == page);
    first.send(Request::Watch {
        thread: Some(1),
        rows: 5,
    });
    wait(|| match server.event()? {
        Event::Heard { link: id, request } => {
            assert_eq!(
                (id, matches!(request, Request::Watch { .. })),
                (link.id, true)
            );
            Some(())
        }
        _ => None,
    });

    // The invitation is used up.
    let second = phone(&stranger, invitation.clone().into());
    wait(|| matches!(second.event()?, ClientEvent::Refused).then_some(()));

    // The phone comes back without it.
    drop(link);
    let (link, paired) = joined(&server);
    assert!(!paired && link.key == own.public);

    server.forget(&own.public);
    drop(link);
    wait(|| is_removed(first.event()?).then_some(()));

    // A key that was never paired gets no further.
    let known = Target {
        secret: None,
        ..invitation.into()
    };
    let third = phone(&stranger, known);
    wait(|| is_removed(third.event()?).then_some(()));
}
