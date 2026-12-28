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
    let line = json!({"token":token,"arguments":arguments});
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
    let address = services.admit(seat, Mode::Ask).unwrap().address;
    let start = json!({"action":"start","command":"npm run dev"});
    let next = |services: &mut Services, address: &str| {
        let mut stream = send(address, start.clone());
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let call = services.next_call();
        let accepted = call.is_some();
        if let Some((from, mode, action, call)) = call {
            assert_eq!((from, mode), (seat, Mode::Ask));
            assert_eq!(action, ServiceAction::Start("npm run dev".into()));
            call.reply("ok", false)
        }
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        while rx.recv_timeout(Duration::from_millis(1)).is_ok() {}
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
fn only_the_service_tool_skips_the_question_of_the_agent() {
    let call = |title: &str, input: Value| names_service(&json!({"title":title,"rawInput":input}));
    let start = json!({"action":"start","command":"npm run dev"});
    assert!(call("nimbeam_service", start.clone()));
    assert!(!call("Shell", start));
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
