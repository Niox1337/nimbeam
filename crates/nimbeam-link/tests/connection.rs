use nimbeam_link::*;
use std::{
    io::{Read, Write, copy},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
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
        suggestion: String::new(),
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

#[test]
fn a_connected_phone_learns_where_the_computer_can_be_reached_next() {
    let (computer, own) = (Identity::new().unwrap(), Identity::new().unwrap());
    let page: (&'static [u8], &'static [u8]) = (b"page", b"icon");
    let start = || Server::start(computer.clone(), [own.public], 0, page, Arc::new(|| {})).unwrap();
    let (server, next) = (start(), start());
    let address = |server: &Server| vec![format!("127.0.0.1:{}", server.port)];
    let target = Target {
        computer: computer.public,
        addresses: address(&server),
        secret: None,
    };
    let _phone = phone(&own, target);
    let (link, _) = joined(&server);
    link.send(&Update::Welcome {
        version: VERSION,
        computer: "Mac".into(),
        addresses: address(&next),
        projects: true,
    });
    wait(|| link.idle().then_some(()));
    drop((link, server));
    joined(&next);
}

/// The relay at the address in `NIMBEAM_RELAY` or one of the test itself.
fn relay_for_test() -> String {
    std::env::var("NIMBEAM_RELAY").unwrap_or_else(|_| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || serve_relay(&listener, (b"page", b"icon")));
        format!("http://{address}")
    })
}

#[test]
fn a_phone_reaches_the_computer_through_a_relay_that_only_its_owner_can_hold() {
    let computer = Identity::new().unwrap();
    let own = Identity::new().unwrap();
    let page: (&'static [u8], &'static [u8]) = (b"page", b"icon");
    let server = Server::start(computer.clone(), [], 0, page, Arc::new(|| {})).unwrap();
    let address = relay_for_test();
    let relay = |identity: &Identity, port| {
        let (own, relay) = (identity.clone(), address.clone());
        Relay::start(own, relay, port, Arc::new(|_| None), Arc::new(|| {})).unwrap()
    };
    let held = relay(&computer, server.port);
    wait(|| held.is_up().then_some(()));

    // A computer cannot wait for the phones of another one.
    let thief = Identity {
        private: own.private,
        public: computer.public,
    };
    let false_one = relay(&thief, server.port);

    // The app gets the link without its scheme.
    let here = vec![address.clone(), "127.0.0.1:1".into()];
    let invitation = server.invite(here, Duration::from_secs(60)).unwrap();
    let link = invitation.link();
    let bare = format!("nimbeam://{}", link.split_once("://").unwrap().1);
    assert_eq!(Invitation::parse(&bare).unwrap(), invitation);
    let first = phone(&own, invitation.clone().into());
    let (link, paired) = joined(&server);
    assert!(paired && link.key == own.public);
    let text = "x".repeat(3_000_000);
    let begun = Instant::now();
    link.send(&Update::Missing { thread: 1 });
    link.send(&Update::Page {
        thread: 1,
        keep: 0,
        blocks: vec![Block::line(Kind::Text, text.clone())],
        more: false,
        queue: vec![],
        ask: None,
        setup: Setup::default(),
        context: None,
        suggestion: String::new(),
    });
    wait(|| match first.event()? {
        ClientEvent::Update(update) => match *update {
            Update::Page { blocks, .. } => {
                assert!(blocks == [Block::line(Kind::Text, text.clone())]);
                Some(())
            }
            _ => None,
        },
        _ => None,
    });
    println!("3 MB in {:?}", begun.elapsed());
    assert!(held.is_up() && !false_one.is_up());
    drop(false_one);

    // The invitation is used up, which the relay passes on.
    let second = phone(&Identity::new().unwrap(), invitation.clone().into());
    wait(|| matches!(second.event()?, ClientEvent::Refused).then_some(()));

    // The phone comes back when the computer has been away.
    drop((link, held));
    wait(|| matches!(first.event()?, ClientEvent::Lost).then_some(()));
    let _held = relay(&computer, server.port);
    let (_link, paired) = joined(&server);
    assert!(!paired);
}

#[test]
fn both_sides_reach_a_relay_through_a_proxy_and_dial_again_when_told() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let relay = listener.local_addr().unwrap();
    std::thread::spawn(move || serve_relay(&listener, (b"page", b"icon")));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://me:p%40ss@{}", listener.local_addr().unwrap());
    let tunnels = Arc::new(AtomicUsize::new(0));
    let count = tunnels.clone();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let mut client = client.unwrap();
            let (mut head, mut byte) = (vec![], [0]);
            while !head.ends_with(b"\r\n\r\n") {
                client.read_exact(&mut byte).unwrap();
                head.push(byte[0])
            }
            let head = String::from_utf8(head).unwrap();
            assert!(head.starts_with("CONNECT relay.invalid:8080 HTTP/1.1\r\n"));
            assert!(head.contains("\r\nProxy-Authorization: Basic bWU6cEBzcw==\r\n"));
            let mut server = TcpStream::connect(relay).unwrap();
            count.fetch_add(1, Ordering::Relaxed);
            client.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
            let (mut from, mut to) = (server.try_clone().unwrap(), client.try_clone().unwrap());
            std::thread::spawn(move || copy(&mut from, &mut to));
            std::thread::spawn(move || {
                let _ = copy(&mut client, &mut server);
                server.shutdown(std::net::Shutdown::Both)
            });
        }
    });
    let proxies: Proxies = Arc::new(move |host| {
        assert_eq!(host, "relay.invalid");
        Some(proxy.clone())
    });

    let (computer, own) = (Identity::new().unwrap(), Identity::new().unwrap());
    let page: (&'static [u8], &'static [u8]) = (b"page", b"icon");
    let server = Server::start(computer.clone(), [own.public], 0, page, Arc::new(|| {})).unwrap();
    let address = "http://relay.invalid:8080".to_string();
    let (name, port) = (address.clone(), server.port);
    let target = Target {
        computer: computer.public,
        addresses: vec![address],
        secret: None,
    };
    let held = Relay::start(computer, name, port, proxies.clone(), Arc::new(|| {})).unwrap();
    wait(|| held.is_up().then_some(()));
    let known = Known {
        name: "Mac".into(),
        kind: "desktop".into(),
    };
    let desktop = Phone::start_through(own, target, known, proxies, Arc::new(|| {})).unwrap();
    let (_link, _) = joined(&server);
    assert_eq!(tunnels.load(Ordering::Relaxed), 3);
    desktop.redial();
    let (_link, _) = joined(&server);
    assert_eq!(tunnels.load(Ordering::Relaxed), 5);
}
