use crate::*;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::Arc,
    time::Duration,
};

/// Sends one call as the tool does and returns the connection.
fn send(address: &str, arguments: Value) -> TcpStream {
    let (port, token) = address.split_once(':').unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port.parse().unwrap())).unwrap();
    let line = json!({"token":token,"tool":"service","arguments":arguments});
    stream.write_all(format!("{line}\n").as_bytes()).unwrap();
    stream
}

#[test]
fn a_service_call_needs_the_token_of_a_running_turn() {
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let notify = Arc::new(move || tx.lock().unwrap().send(()).unwrap());
    let mut services = Services::start("nimbeam".into(), notify).unwrap();
    let seat = job(Agent::Codex).seat;
    let address = services.admit(seat, Mode::Ask, "/copy").unwrap().address;
    let start = json!({"action":"start","command":"npm run dev"});
    let next = |services: &mut Services, address: &str| {
        let mut stream = send(address, start.clone());
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let call = services.next_call();
        let accepted = call.is_some();
        if let Some((from, mode, action, call)) = call {
            assert_eq!((from, mode), (seat, Mode::Ask));
            assert_eq!(call.folder, "/copy");
            assert_eq!(action, ServiceAction::Start("npm run dev".into()));
            call.reply("ok", false)
        }
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        // The second notice tells that the caller is gone.
        drop(stream);
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        (accepted, text)
    };
    assert_eq!(
        next(&mut services, &address),
        (true, r#"{"text":"ok","error":false}"#.into())
    );
    let (port, _) = address.split_once(':').unwrap();
    assert!(!next(&mut services, &format!("{port}:guess")).0);
    services.dismiss(seat);
    assert!(!next(&mut services, &address).0);
}

#[test]
fn a_read_only_turn_may_ask_and_read_settings_but_not_start_a_service() {
    let mut services = Services::start("nimbeam".into(), Arc::new(|| ())).unwrap();
    let mut j = job(Agent::Gemini);
    j.mode = Mode::ReadOnly;
    j.services = services.admit(j.seat, j.mode, "/a");
    let link = j.services.as_ref().unwrap();
    let start = json!({"title":"nimbeam_service","rawInput":{"action":"start","command":"ls"}});
    let ask = json!({"title":"nimbeam_ask","rawInput":{"question":"Which?"}});
    let read = json!({"title":"nimbeam_settings","rawInput":{"read":"prefs"}});
    assert!(!link.offers(&start) && link.offers(&ask) && link.offers(&read));
    let open = json!({"title":"nimbeam_app","rawInput":{"do":"open","thread":7}});
    assert!(link.offers(&open));
    let part = Seat {
        part: Some(0),
        ..j.seat
    };
    assert!(!services.admit(part, j.mode, "/a").unwrap().offers(&open));
}

#[test]
fn an_agent_on_a_host_never_operates_the_apps_of_this_computer() {
    let mut services = Services::start("nimbeam".into(), Arc::new(|| ())).unwrap();
    services.computer = true;
    let host = remote_folder(&ssh_target("dev@box").unwrap(), "/work");
    assert!(services.operates("/work") && !services.operates(&host));
}

#[test]
fn an_action_in_the_app_needs_its_fields() {
    let parse = |value: Value| parse_app(&value);
    let sent = AppAction::Send(7, "Go on".into());
    assert_eq!(
        parse(json!({"do":"send","thread":"7","prompt":" Go on "})),
        Ok(ServiceAction::App(sent))
    );
    for bad in [
        json!({"do":"send","thread":7}),
        json!({"do":"open"}),
        json!({"do":"new","prompt":"Go","agent":"Nobody"}),
        json!({"do":"wake","prompt":"Look"}),
        json!({"do":"wake","prompt":"Look","minutes":0}),
        json!({"do":"quit"}),
    ] {
        assert!(parse(bad).is_err());
    }
}

#[test]
fn an_answer_goes_to_the_question_it_was_given_to() {
    let mut g = Stage {
        threads: vec![Thread::new(1, "Check", Setup::default())],
        ..Default::default()
    };
    let seat = job(Agent::Gemini).seat;
    for id in ["service 1", "service 2"] {
        g.hear(
            seat,
            Event::Ask(Ask {
                id: id.into(),
                service: true,
                questions: vec![Enquiry {
                    multiple: true,
                    options: ["A", "B"]
                        .map(|label| OptionRow {
                            label: label.into(),
                            ..Default::default()
                        })
                        .into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
        )
    }
    g.questions[0].ask.questions[0].choose(1);
    assert!(!g.respond(seat, "service 2", FormAction::Accept));
    g.questions[0].ask.questions[0].write("C".into());
    assert!(g.respond(seat, "service 1", FormAction::Accept));
    assert!(!g.respond(seat, "service 2", FormAction::Accept));
    let answer = ("service 1".to_owned(), Some("B\nC".to_owned()));
    assert_eq!(g.service_answers, [answer]);
    assert!(g.deliveries.is_empty() && g.questions.len() == 1);
}

#[test]
fn only_the_service_tool_skips_the_question_of_the_agent() {
    let call =
        |title: &str, input: Value| names_tool(&json!({"title":title,"rawInput":input}), "service");
    let start = json!({"action":"start","command":"npm run dev"});
    assert!(call("nimbeam_service", start.clone()));
    assert!(!call("Shell", start.clone()));
    let inside = |server: &str| json!({"Arguments":start,"ServerName":server,"ToolName":"service"});
    assert!(call("Shell", inside("nimbeam")) && !call("Shell", inside("other")));
    assert!(!call("nimbeam_service", json!({"command":"rm -r build"})));
    assert!(!call(
        "nimbeam_service; rm -r build",
        json!({"action":"output"})
    ));
    assert!(!call(
        "nimbeam_service",
        json!({"action":"output","path":"/"})
    ));
}
