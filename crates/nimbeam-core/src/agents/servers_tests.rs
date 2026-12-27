use crate::{agents::claude::claude_arguments, agents::codex::codex_session, *};
use serde_json::{Value, json};

fn stage() -> Stage {
    let mut g = Stage::default();
    g.threads.push(Thread::new(1, "Test", Setup::default()));
    g.instructions.insert(String::new(), "Be brief".into());
    g.servers = serde_json::from_value(json!([
        {"name":"files","command":r#""C:\My Tools\files.exe" --root ${HOME}"#,"env":["PATH"]},
        {"name":"web","url":"https://example.com/mcp","token":"PATH"},
        {"name":"NimBeam","command":"other"},
        {"name":"unused","command":"unused","off":true}
    ]))
    .expect("servers");
    g
}

fn equipped(agent: Agent, mode: Mode) -> Job {
    let mut job = Job {
        seat: Seat {
            thread: 1,
            agent,
            ..Default::default()
        },
        prompt: "Hello".into(),
        folder: "/work".into(),
        mode,
        ..Default::default()
    };
    stage().equip(0, &mut job);
    job
}

fn sent(events: &[Event]) -> String {
    let lines = events.iter().filter_map(|e| match e {
        Event::Send(line) => Some(line.as_str()),
        _ => None,
    });
    lines.collect()
}

#[test]
fn every_agent_gets_instructions_and_servers_without_a_value_in_arguments_or_files() {
    let secret = std::env::var("PATH").expect("PATH");

    let job = equipped(Agent::Claude, Mode::Ask);
    let files = run_files(&job);
    assert_eq!(files[0], ("--append-system-prompt-file", "Be brief".into()));
    let servers: Value = serde_json::from_str(&files[1].1).expect("servers");
    let servers = &servers["mcpServers"];
    assert_eq!(servers.as_object().map(|s| s.len()), Some(2));
    assert_eq!(servers["files"]["command"], r"C:\My Tools\files.exe");
    assert_eq!(servers["files"]["args"][1], "${NIMBEAM_DOLLAR}{HOME}");
    assert_eq!(servers["files"]["env"]["PATH"], "${NIMBEAM_MCP_PATH}");
    assert_eq!(
        servers["web"]["headers"]["Authorization"],
        "Bearer ${NIMBEAM_MCP_PATH}"
    );
    assert!(run_variables(&job).contains(&("NIMBEAM_MCP_PATH".into(), secret.clone())));
    let open = format!("{files:?}{:?}", claude_arguments(job));
    assert!(!open.contains(&secret));

    let line = codex_session(&equipped(Agent::Codex, Mode::Ask));
    let params = &serde_json::from_str::<Value>(&line).expect("line")["params"];
    assert_eq!(params["developerInstructions"], "Be brief");
    let files = &params["config"]["mcp_servers.files"];
    assert_eq!(files["env_vars"], json!(["PATH"]));
    assert_eq!(files["default_tools_approval_mode"], "prompt");
    assert!(!line.contains(&secret));

    let mut job = equipped(Agent::Gemini, Mode::Ask);
    let old = r#"{"id":1,"result":{"agentCapabilities":{}}}"#;
    let new = sent(&decode(&mut job, old));
    assert!(new.contains(r#""name":"files""#) && !new.contains("example.com"));
    let first = sent(&decode(&mut job, r#"{"id":2,"result":{"sessionId":"s"}}"#));
    assert!(first.contains(r"<instructions>\nBe brief\n</instructions>\n\nHello"));

    for agent in [Agent::Claude, Agent::Codex, Agent::Gemini] {
        assert!(equipped(agent, Mode::ReadOnly).servers.is_empty());
    }
}
