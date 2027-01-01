#![cfg(unix)]
use nimbeam_core::*;
use std::{fs, ops::ControlFlow, os::unix::fs::PermissionsExt, thread, time::Duration};

/// Speaks ACP when it gets the two arguments of its command line. Writes each request to a file.
const PROGRAM: &str = r#"#!/bin/sh
cd "${0%/*}"
[ "$1/$2/$3" = "acp/two words/" ] || exit 3
while read -r line; do
  echo "$line" >>heard
  case $line in
  *'"initialize"'*) echo '{"id":1,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"sessionCapabilities":{"delete":{}}}}}' ;;
  *'"session/new"'*) echo '{"id":2,"result":{"sessionId":"own","models":{"currentModelId":"b","availableModels":[{"modelId":"a","name":"A"},{"modelId":"b","name":"B"}]}}}' ;;
  *'"session/delete"'*) echo '{"id":8,"result":{}}' ;;
  *'"session/load"'*) echo '{"id":2,"result":{}}' ;;
  *'"session/prompt"'*)
    echo '{"id":"9","method":"session/request_permission","params":{"sessionId":"own","toolCall":{"toolCallId":"t","kind":"execute","title":"rm"},"options":[{"optionId":"yes","name":"Yes","kind":"allow_once"},{"optionId":"no","name":"No","kind":"reject_once"}]}}' ;;
  *'"optionId"'*)
    echo '{"method":"session/update","params":{"sessionId":"own","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Done"}}}}'
    echo '{"id":4,"result":{"stopReason":"end_turn"}}' ;;
  esac
done
"#;

fn custom(id: u64, name: &str, command: String) -> CustomAgent {
    CustomAgent {
        id,
        name: name.into(),
        command,
        icon: String::new(),
    }
}

#[test]
fn an_added_agent_runs_its_command_and_goes_on_in_its_own_session() {
    let dir = concat!(env!("CARGO_TARGET_TMPDIR"), "/custom agent");
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap();
    // SAFETY: This is the only test of the program, and nothing else reads the environment yet.
    unsafe { std::env::set_var("NIMBEAM_HOME", format!("{dir}/data")) }
    let program = format!("{dir}/program");
    fs::write(&program, PROGRAM).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    know_custom_agents(&[
        custom(7, "Own Agent", format!("'{program}' acp \"two words\"")),
        custom(8, "Missing", format!("{dir}/none")),
    ]);
    let agent = Agent::Custom(7);
    assert_eq!(installed(vec![agent, Agent::Custom(8)]), [agent]);
    assert_eq!(Agent::parse("own agent"), Some(agent));

    let setup = Setup {
        conductor: agent,
        mode: Mode::ReadOnly,
        folder: dir.into(),
        ..Setup::default()
    };
    let mut g = Stage::default();
    g.threads.push(Thread::new(1, "Check", setup.clone()));
    g.available.push(Member { agent, account: 0 });
    g.threads[0].remember(Agent::Custom(8), "other", 0);
    let wake = Wake::new(std::sync::Arc::new(|| ()), 0);
    let mut players = Vec::new();
    for turn in 1..=2 {
        g.threads[0].queue.push(Queued {
            id: turn,
            prompt: Prompt {
                text: "Go".into(),
                files: Vec::new(),
                from: None,
            },
            setup: setup.clone(),
            cue: false,
        });
        assert!(g.send_next(0));
        for _ in 0..1000 {
            conduct(&mut g, &mut players, turn, &wake);
            if !g.busy(1) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let last = g.threads[0].entries.last().unwrap();
        assert_eq!((last.kind, &*last.text), (EntryKind::Reply, "Done"));
        // The saved text of a thread is what the next start of the application reads.
        let saved = serde_json::to_string(&g.threads[0]).unwrap();
        g.threads[0] = serde_json::from_str(&saved).unwrap();
    }
    let t = &g.threads[0];
    assert_eq!(t.session(agent, 0), "own");
    assert_eq!(t.session(Agent::Custom(8), 0), "other");
    assert_eq!(prompts_to(&g.threads, Member { agent, account: 0 }), 2);
    let heard = fs::read_to_string(format!("{dir}/heard")).unwrap();
    let count = |text: &str| heard.matches(text).count();
    assert_eq!((count("session/new"), count("session/load")), (1, 1));
    assert_eq!(
        (count(r#""optionId":"no""#), count(r#""optionId":"yes""#)),
        (2, 0)
    );

    fs::remove_file(format!("{dir}/heard")).unwrap();
    let mut search = list_models(agent, &mut g, 1, &wake).unwrap();
    let (list, fault) = loop {
        match search.poll(1, &wake) {
            ControlFlow::Continue(next) => search = next,
            ControlFlow::Break(found) => break found,
        }
        thread::sleep(Duration::from_millis(5));
    };
    let names: Vec<_> = list.names.iter().map(|m| &*m.id).collect();
    assert_eq!((names, &*list.default, &*fault), (vec!["a", "b"], "b", ""));
    let heard = fs::read_to_string(format!("{dir}/heard")).unwrap();
    assert!(heard.contains("session/delete") && !heard.contains("session/prompt"));
}
