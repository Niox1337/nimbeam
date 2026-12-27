use crate::test_dir::TempDir;
use crate::{import::list_conversations, *};
use std::{collections::BTreeMap, fs, path::Path};

const CLAUDE_ID: &str = "11111111-2222-4333-8444-555555555555";
const CODEX_ID: &str = "019a0000-1111-7222-8333-444444444444";

fn files(dir: &Path, out: &mut BTreeMap<std::path::PathBuf, Vec<u8>>) {
    for item in fs::read_dir(dir).expect("folder").flatten() {
        if item.path().is_dir() {
            files(&item.path(), out)
        } else {
            out.insert(item.path(), fs::read(item.path()).expect("file"));
        }
    }
}

#[test]
fn stored_sessions_become_threads_and_stay_untouched() {
    let dir = TempDir::new().expect("folder");
    let work = dir.0.clone();
    let slug: String = work
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let root = Path::new(&work).join("agents");
    let project = root.join("projects").join(slug);
    let day = root.join("sessions/2026/01/02");
    fs::create_dir_all(&project).expect("folder");
    fs::create_dir_all(&day).expect("folder");
    let claude = [
        r#"{"type":"user","uuid":"a","parentUuid":null,"cwd":"WORK","message":{"role":"user","content":"Rewound"}}"#,
        r#"{"type":"user","uuid":"b","parentUuid":null,"cwd":"WORK","message":{"role":"user","content":[{"type":"text","text":"<system-reminder>\nHidden\n</system-reminder>"},{"type":"text","text":"Add a lamp"}]}}"#,
        r#"{"type":"assistant","uuid":"c","parentUuid":"b","message":{"id":"m","content":[{"type":"text","text":"I look first."}]}}"#,
        r#"{"type":"assistant","uuid":"d","parentUuid":"c","mess"#,
        r#"{"type":"assistant","uuid":"e","parentUuid":"c","message":{"id":"m","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"WORK/lamp.rs"}}]}}"#,
        r#"{"type":"assistant","uuid":"f","parentUuid":"e","message":{"id":"m","content":[{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"make"}}]}}"#,
        r#"{"type":"user","uuid":"g","parentUuid":"e","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#,
        r#"{"type":"user","uuid":"h","parentUuid":"f","message":{"content":[{"type":"tool_result","tool_use_id":"t2","is_error":true,"content":"Exit code 2\nno"}]}}"#,
        r#"{"type":"user","uuid":"i","parentUuid":"h","isMeta":true,"message":{"content":"Injected"}}"#,
        r#"{"type":"assistant","uuid":"j","parentUuid":"i","message":{"id":"n","content":[{"type":"text","text":"The lamp is on."}]}}"#,
        r#"{"type":"ai-title","aiTitle":"Lamp work"}"#,
    ]
    .join("\n")
    .replace("WORK", &work);
    let codex = [
        r#"{"type":"session_meta","payload":{"id":"ID","cwd":"WORK","source":"cli"}}"#,
        r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>x</environment_context>"}]}}"#,
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"1","content":[{"type":"text","text":"<environment_context>x</environment_context>\nPaint the door"}]}}}"#,
        r#"{"type":"event_msg","payload":{"type":"item_comp"#,
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"2","command":["/bin/zsh","-lc","make door"],"exit_code":0,"status":"completed"}}}"#,
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"FileChange","id":"3","changes":{"WORK/door.rs":{"type":"add","content":""}},"status":"completed"}}}"#,
        r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"4","content":[{"type":"Text","text":"The door is blue."}]}}}"#,
    ]
    .join("\n")
    .replace("WORK", &work)
    .replace("ID", CODEX_ID);
    fs::write(project.join(format!("{CLAUDE_ID}.jsonl")), claude).expect("file");
    let packed = zstd::encode_all(codex.as_bytes(), 0).expect("packed");
    fs::write(day.join(format!("rollout-{CODEX_ID}.jsonl.zst")), packed).expect("file");
    let mut before = BTreeMap::new();
    files(&root, &mut before);

    let roots = [Agent::Claude, Agent::Codex].map(|agent| {
        let account = 0;
        (Member { agent, account }, root.clone())
    });
    let known = [CLAUDE_ID.to_owned()].into();
    assert_eq!(list_conversations(&roots, &known).len(), 1);
    let found = list_conversations(&roots, &Default::default());
    let told = |agent: Agent, title: &str, session: &str| {
        let c = found.iter().find(|c| c.member.agent == agent).expect("one");
        assert_eq!(
            (c.title.as_str(), c.folder.as_str()),
            (title, work.as_str())
        );
        let (t, shortened) = import_conversation(c).expect("thread");
        assert!(!shortened);
        assert_eq!(t.session(agent, 0), session);
        assert_eq!(t.catch_up(agent, false, 0, ""), "");
        t.entries
            .iter()
            .map(|e| format!("{:?} {} {}", e.kind, e.text, e.failed))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        told(Agent::Claude, "Lamp work", CLAUDE_ID),
        [
            "Prompt Add a lamp false",
            "Reply I look first. false",
            "Step Read  lamp.rs false",
            "Step Bash  make true",
            "Reply The lamp is on. false",
        ]
    );
    assert_eq!(
        told(Agent::Codex, "Paint the door", CODEX_ID),
        [
            "Prompt Paint the door false",
            "Step Run  make door false",
            "Step Edit  door.rs false",
            "Reply The door is blue. false",
        ]
    );
    let mut after = BTreeMap::new();
    files(&root, &mut after);
    assert_eq!(before, after);
}
