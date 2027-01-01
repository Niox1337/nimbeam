use crate::{test_dir::TempDir, *};
use std::{fs, io};

#[test]
fn a_saved_thread_without_data_for_an_agent_can_still_use_it() -> serde_json::Result<()> {
    let mut t: Thread = serde_json::from_str(
        r#"{"id":1,"title":"Old","folder":"/tmp","conductor":"Claude","orchestra":false,"edits":true,"sessions":["abc"],"seen":[1],"phase":"Idle","entries":[{"kind":"Prompt","agent":"Claude","text":"Hello"}],"score":[]}"#,
    )?;
    assert_eq!(t.session(Agent::Claude, 0), "abc");
    assert_eq!(t.session(Agent::Codex, 0), "");
    assert_eq!(t.catch_up(Agent::Claude, false, 0, ""), "");
    assert!(t.catch_up(Agent::Codex, false, 0, "").contains("Hello"));
    t.remember(Agent::Codex, "xyz", 0);
    t.mark_seen(Agent::Codex, 0);
    assert_eq!(t.session(Agent::Codex, 0), "xyz");
    assert_eq!(t.catch_up(Agent::Codex, false, 0, ""), "");
    Ok(())
}

#[test]
fn settings_read_older_accounts_and_use_the_agent_switch_for_all_of_them() -> serde_json::Result<()>
{
    let old: Settings = serde_json::from_str(r#"{"agents":["Codex"]}"#)?;
    assert!(old.uses(Agent::Codex) && old.accounts.is_empty());
    let mut s: Settings = serde_json::from_str(
        r#"{"agents":["Claude"],"accounts":[{"id":5,"agent":"Claude","name":"Work","on":false}]}"#,
    )?;
    assert!(s.uses(Agent::Claude) && s.members(Agent::Claude).len() == 2);
    s.turn(Agent::Claude, false);
    assert!(!s.uses(Agent::Claude) && s.accounts[0].name == "Work");
    assert!(!serde_json::to_string(&s)?.contains("\"on\""));
    Ok(())
}

#[test]
fn pinning_a_closed_thread_preserves_its_history_and_refuses_damaged_or_misplaced_files()
-> io::Result<()> {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let path = format!("{dir}/7.json");
    let mut t = Thread::new(
        7,
        "Parser",
        Setup {
            folder: "/work".into(),
            ..Default::default()
        },
    );
    t.push(EntryKind::Prompt, Agent::Claude, "Check");
    t.entries[0].account = 2;
    t.push(EntryKind::Step, Agent::Claude, "Read file");
    t.push(EntryKind::Reply, Agent::Claude, "Finished");
    save(dir, &t)?;
    let mut threads = load(dir);
    assert!(threads[0].entries.is_empty() && threads[0].entry_count() == 3);
    assert_eq!(
        prompts_to(
            &threads,
            Member {
                agent: Agent::Claude,
                account: 2
            }
        ),
        1
    );
    let mut reading = threads[0].clone();
    threads[0].inbox.place = Place::Settled(1);
    t.inbox = threads[0].inbox;
    save(dir, &threads[0])?;
    let mut rename = threads[0].clone();
    reading.read_entries(dir)?;
    threads[0].pinned = true;
    t.pinned = true;
    save(dir, &threads[0])?;
    assert!(threads[0].away.is_some());
    assert_eq!(fs::read_to_string(&path)?, serde_json::to_string(&t)?);
    assert!(threads[0].install_entries(reading));
    rename.pinned = true;
    rename.title = "Renamed".into();
    save(dir, &rename)?;
    threads[0].title.clone_from(&rename.title);
    threads[0].push(EntryKind::Prompt, Agent::Claude, "Next");
    save(dir, &threads[0])?;
    t = threads[0].clone();
    assert_eq!(fs::read(&path)?, serde_json::to_vec(&t)?);
    threads[0].drop_entries();
    t.entries[2].text = "Replaced".into();
    fs::write(&path, serde_json::to_vec(&t)?)?;
    threads[0].read_entries(dir)?;
    assert_eq!(threads[0].entries[2].text, "Replaced");
    threads[0].queue.push(Queued::default());
    save(dir, &threads[0])?;
    let mut queued = load(dir).remove(0);
    assert!(queued.away.is_none());
    let changed = fs::read_to_string(&path)?.replace("Replaced", "External");
    write_whole(&path, &changed)?;
    queued.pinned = false;
    assert!(save(dir, &queued).is_err());
    assert_eq!(fs::read_to_string(&path)?, changed);
    threads[0].drop_entries();
    let mut array = serde_json::to_value(&t)?;
    array["entries"][2] = serde_json::json!(["Reply", "Claude", "Replaced"]);
    let mut other = t.clone();
    other.id = 8;
    t.entries.clear();
    for damaged in [
        "{".to_owned(),
        array.to_string(),
        serde_json::to_string(&other)?,
        serde_json::to_string(&t)?,
    ] {
        fs::write(&path, &damaged)?;
        assert!(threads[0].read_entries(dir).is_err());
        assert!(save(dir, &threads[0]).is_err());
        assert_eq!(fs::read_to_string(&path)?, damaged);
    }
    Ok(())
}

#[test]
fn an_open_thread_cannot_replace_unreadable_or_longer_history() -> io::Result<()> {
    let temp = TempDir::new()?;
    let dir = &temp.timeline();
    let path = format!("{dir}/7.json");
    let mut t = Thread::new(7, "Parser", Setup::default());
    assert!(save(dir, &t).is_err());
    t.push(EntryKind::Prompt, Agent::Claude, "Check");
    t.push(EntryKind::Reply, Agent::Claude, "Finished");
    save(dir, &t)?;
    let full = fs::read(&path)?;
    t.entries.pop();
    assert!(save(dir, &t).is_err());
    assert_eq!(fs::read(&path)?, full);
    fs::write(&path, b"{")?;
    let (threads, skipped) = load_with_report(dir);
    assert!(threads.is_empty());
    assert_eq!(skipped.files, ["7.json"]);
    assert!(save(dir, &t).is_err());
    let mut stage = Stage::default();
    stage.threads.push(t);
    assert!(!stage.delete(dir, 7));
    assert!(archive(dir, 7).is_err());
    assert_eq!(fs::read(&path)?, b"{");
    protect_threads(dir)?;
    let damaged = format!("{}/archive/7.json", temp.0);
    fs::rename(&path, &damaged)?;
    assert!(delete_archived(dir, 7).is_err());
    assert!(restore_archived(dir, 7).is_err());
    assert!(save(dir, &stage.threads[0]).is_err());
    assert_eq!(fs::read(damaged)?, b"{");
    Ok(())
}
