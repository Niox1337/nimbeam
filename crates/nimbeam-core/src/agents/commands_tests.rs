use crate::*;

use super::{activity_tests::hear_line, agents_tests::send};
use crate::test_dir::TempDir;

#[test]
fn codex_sends_the_enabled_skill_from_this_folder_and_keeps_the_earlier_conversation() {
    let mut j = job(Agent::Codex);
    let mut t = Thread::new(
        1,
        "Work",
        Setup {
            folder: "/work".into(),
            ..Default::default()
        },
    );
    t.push(EntryKind::Reply, Agent::Claude, "Earlier reply");
    j.prompt = t.catch_up(
        Agent::Codex,
        false,
        0,
        &conductor_brief("/read now", &[Agent::Codex], false, &[]),
    );
    assert!(send(&decode(&mut j, r#"{"id":1,"result":{}}"#)[0]).contains("skills/list"));
    let skills = decode(
        &mut j,
        r#"{"id":4,"result":{"data":[{"cwd":"/work","skills":[{"name":"read","enabled":false,"path":"/off"},{"name":"read","enabled":true,"path":"/on"}]}]}}"#,
    );
    assert!(send(&skills[1]).contains("thread/start"));
    let turn = decode(&mut j, r#"{"id":2,"result":{"thread":{"id":"t"}}}"#);
    let line = send(&turn[1]);
    assert!(line.contains(r#""text":"$read now\n\nYou are"#) && line.contains("Earlier reply"));
    assert!(line.contains(r#"{"type":"skill","name":"read","path":"/on"}"#));
}

#[test]
fn command_caches_keep_projects_apart_and_unscoped_commands_cannot_enable_compact()
-> std::io::Result<()> {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    std::fs::create_dir_all(dir)?;
    std::fs::write(
        format!("{dir}/../commands.json"),
        r#"[{"agent":"OpenCode","items":[{"name":"compact","description":"Old"}]}]"#,
    )?;
    let mut g = Stage {
        commands: load_commands(dir),
        threads: vec![Thread::new(
            1,
            "",
            Setup {
                folder: "/work".into(),
                ..Default::default()
            },
        )],
        ..Default::default()
    };
    assert!(g.commands.lists.len() == 1 && !g.commands.offers_compact(Agent::OpenCode, "/work"));
    let mut j = job(Agent::OpenCode);
    hear_line(
        &mut g,
        &mut j,
        r#"{"method":"session/update","params":{"update":{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact","description":"Compact context","input":{"hint":"[notes]"}}]}}}"#,
    );
    assert!(g.commands.keep(dir, std::mem::take(&mut g.command_lists)));
    assert!(g.commands.keep(
        dir,
        vec![CommandList {
            agent: Agent::OpenCode,
            folder: "/other".into(),
            items: vec![Slash {
                name: "review".into(),
                ..Default::default()
            }]
        }]
    ));
    let saved = load_commands(dir);
    assert!(
        saved.offers_compact(Agent::OpenCode, "/work")
            && !saved.offers_compact(Agent::OpenCode, "/other")
    );
    let item = &saved.lists[1].items[0];
    assert!(item.hint == "[notes]" && item.description == "Compact context");
    let mut pi = job(Agent::Pi);
    assert!((Agent::Pi.profile().opening)(pi.clone()).contains(r#""type":"get_commands""#));
    assert!(
        decode(
            &mut pi,
            r#"{"type":"response","command":"get_commands","success":false}"#
        )
        .is_empty()
    );
    let events = decode(
        &mut pi,
        r#"{"type":"response","command":"get_commands","success":true,"data":{"commands":[{"name":"skill:read"}]}}"#,
    );
    assert!(matches!(&events[0],Event::Commands(list) if list.items[0].name=="skill:read"));
    Ok(())
}
