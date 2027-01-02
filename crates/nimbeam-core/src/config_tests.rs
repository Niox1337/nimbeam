use crate::{config::read_config, test_dir::TempDir, *};
use std::{fs, io};

#[test]
fn config_fields_fail_independently_and_enum_spelling_does_not_change_other_strings()
-> serde_json::Result<()> {
    let mut notice = String::new();
    let s = read_config(
        &serde_json::from_str(
            r#"{"agents":["OpenCODE","Trae"],"prefs":{"theme":"no","mode":"rEaDoNLy","text_size":1234,"editor":"Zed","badge":false},"accounts":[{"agent":"pi","name":"Work","id":18446744073709551615}],"choices":[{"agent":"GEMINI","model":"ABC"}]}"#,
        )?,
        &mut notice,
    )?;
    assert_eq!(
        notice,
        "config.json: accounts, theme, text_size are not valid"
    );
    assert_eq!(s.agents, [Agent::OpenCode, Agent::TRAE]);
    assert!(s.accounts.is_empty());
    assert_eq!(s.prefs.theme, Theme::System);
    assert_eq!(s.prefs.mode, Mode::ReadOnly);
    assert_eq!(s.prefs.text_size, 14);
    assert!(!s.prefs.badge);
    assert_eq!(s.prefs.editor, "Zed");
    assert_eq!(s.choices.len(), 1);
    assert_eq!(s.choices[0].agent, Agent::Gemini);
    assert_eq!(s.choices[0].model, "ABC");
    let old = read_config(
        &serde_json::from_str(
            r#"{"agents":42,"prefs":{"edits":false,"theme":"lIGht"},"appearance":"invalid","shortcuts":5}"#,
        )?,
        &mut notice,
    )?;
    assert!(
        old.agents.is_empty()
            && old.prefs.mode == Mode::ReadOnly
            && old.prefs.theme == Theme::Light
    );
    assert!(
        notice.contains("agents") && notice.contains("appearance") && notice.contains("shortcuts")
    );
    let bad = read_config(
        &serde_json::from_str(r#"{"prefs":{"mode":"wrong","confirm_quit":false}}"#)?,
        &mut notice,
    )?;
    assert!(bad.prefs.mode == Mode::Ask && !bad.prefs.confirm_quit);
    assert_eq!(notice, "config.json: mode is not valid");
    Ok(())
}

#[test]
fn a_simultaneous_editor_replacement_and_preference_change_preserve_unknown_fields()
-> io::Result<()> {
    let temp = TempDir::new()?;
    let mut c = load_config(&temp.0, &[]);
    assert!(!fs::read_to_string(&c.path)?.contains("schema"));
    let base = c.settings.clone();
    let mut local = base.clone();
    local.prefs.text_size = 18;
    fs::write(
        &c.path,
        r#"{"$schema":"schema","prefs":{"theme":"DaRK","extra":true},"accounts":[{"agent":"CODEX","name":"Me","id":7,"x":1}],"pictures":{"future":{"a":1}}}"#,
    )?;
    c.sync(&base, &local, ConfigAction::Save);
    let text = fs::read_to_string(&c.path)?;
    assert_eq!(c.notice, "");
    assert_eq!(c.settings.prefs.theme, Theme::Dark);
    assert_eq!(c.settings.prefs.text_size, 18);
    for part in [
        "\n  \"agents\"",
        "\"theme\": \"dark\"",
        "\"agent\": \"codex\"",
        "\"extra\": true",
        "\"x\": 1",
        "future",
        "schema",
    ] {
        assert!(text.contains(part));
    }
    c.sync(&base, &base, ConfigAction::Read);
    assert!(!c.changed);
    let mut next = local.clone();
    next.prefs.badge = false;
    c.sync(&local, &next, ConfigAction::Save);
    assert!(
        c.settings.prefs.theme == Theme::Dark
            && !c.settings.prefs.badge
            && c.settings.prefs.text_size == 18
    );
    fs::write(
        &c.path,
        r#"{"prefs":{"text_size":1234},"accounts":[{"agent":"codex","name":"Me","id":0}]}"#,
    )?;
    c.sync(&next, &next, ConfigAction::Read);
    let read = c.settings.clone();
    let mut quiet = read.clone();
    quiet.prefs.badge = !read.prefs.badge;
    c.sync(&read, &quiet, ConfigAction::Save);
    let text = fs::read_to_string(&c.path)?;
    assert!(text.contains("1234") && text.contains("\"Me\""));
    let saved = c.settings.clone();
    c.sync(&saved, &saved, ConfigAction::Save);
    assert!(!c.changed);
    Ok(())
}

#[test]
fn invalid_json_blocks_saves_until_repair_or_explicit_restoration() -> io::Result<()> {
    let temp = TempDir::new()?;
    fs::write(
        format!("{}/config.json", temp.0),
        r#"{"prefs":{"text_size":17},"future":123}"#,
    )?;
    let mut c = load_config(&temp.0, &[]);
    let base = c.settings.clone();
    let broken = "{\n  \"prefs\": !}";
    fs::write(&c.path, broken)?;
    c.sync(&base, &Settings::default(), ConfigAction::Save);
    assert!(c.blocked && c.notice.contains("line 2") && c.settings.prefs.text_size == 17);
    assert_eq!(fs::read_to_string(&c.path)?, broken);
    c = load_config(&temp.0, &[]);
    assert!(c.blocked && c.settings.prefs.text_size == 17);
    c.sync(&base, &base, ConfigAction::Restore);
    assert!(
        !c.blocked
            && c.settings.prefs.text_size == 17
            && fs::read_to_string(&c.path)?.contains("future")
    );
    fs::write(&c.path, broken)?;
    c.sync(&base, &base, ConfigAction::Read);
    fs::write(&c.path, "{}")?;
    c.sync(&base, &base, ConfigAction::Read);
    assert!(!c.blocked && c.settings.prefs.text_size == 14);
    assert_eq!(fs::read_to_string(&c.path)?, "{}");
    Ok(())
}

#[test]
fn restored_shortcuts_leave_the_file_and_other_keys_stay() -> io::Result<()> {
    let temp = TempDir::new()?;
    fs::write(
        format!("{}/config.json", temp.0),
        r#"{"shortcuts":{"find":"mod+j","undo":"","later":"x"},"pictures":{"background_fit":"Tile","background_area":"desk"}}"#,
    )?;
    let mut c = load_config(&temp.0, &[]);
    assert_eq!(c.settings.pictures.background_fit, "tile");
    assert!(c.notice.contains("background_area"));
    let base = c.settings.clone();
    let mut local = base.clone();
    let at = base.bindings().index["find"];
    assert_eq!(base.bindings().rows[at].keys[0].text(), "mod+j");
    local.rebind(at, &base.bindings().rows[at].defaults);
    c.sync(&base, &local, ConfigAction::Save);
    let text = fs::read_to_string(&c.path)?;
    assert!(!text.contains(r#""find""#) && text.contains("undo") && text.contains("later"));
    Ok(())
}

#[test]
fn projects_keep_their_settings_and_unknown_fields_when_another_setting_changes() -> io::Result<()>
{
    let temp = TempDir::new()?;
    let mut c = load_config(&temp.0, &[]);
    fs::write(
        &c.path,
        r#"{"instructions":"Be brief.","projects":[{"folder":"/work/a","agent":"CODEX","mode":"auto","instructions":"Use tabs.","icon":"x"},{"folder":"/work/b","agent":"no"}],"servers":[{"name":"docs","url":"https://example.com/mcp"}],"templates":[7]}"#,
    )?;
    let base = c.settings.clone();
    c.sync(&base, &base, ConfigAction::Read);
    assert_eq!(c.notice, "config.json: templates is not valid");
    let base = c.settings.clone();
    assert_eq!(base.projects[0].agent, Some(Agent::Codex));
    assert_eq!(base.projects[0].mode, Some(Mode::Auto));
    assert_eq!(base.projects[1].agent, None);
    assert_eq!(base.instructions_for("/work/a"), "Be brief.\n\nUse tabs.");
    assert_eq!(base.instructions_for("/work"), "Be brief.");
    let mut local = base.clone();
    local.set_project(Project {
        name: "Parser".into(),
        ..base.projects[0].clone()
    });
    local.set_project(Project {
        folder: "/work/b".into(),
        ..Project::default()
    });
    c.sync(&base, &local, ConfigAction::Save);
    let text = fs::read_to_string(&c.path)?;
    assert!(text.contains(r#""icon": "x""#) && text.contains(r#""agent": "codex""#));
    assert!(text.contains("https://example.com/mcp") && !text.contains("/work/b"));
    assert_eq!(c.settings, local);

    let base = local.clone();
    local.projects[0].description = "Typed".into();
    local.projects[0].roadmap.push(RoadmapRow {
        text: "Test".into(),
        done: false,
    });
    fs::write(
        &c.path,
        r#"{"projects":[{"folder":"/work/a","description":"Edited","instructions":"Keep","roadmap":[{"text":"Build","done":true}]},{"folder":"/work/c"}]}"#,
    )?;
    c.sync(&base, &local, ConfigAction::Save);
    let project = c.settings.project("/work/a").unwrap();
    assert_eq!(project.description, "Typed");
    assert_eq!(project.instructions, "Keep");
    assert_eq!(project.roadmap[0].text, "Test");
    assert!(project.roadmap[1].done);
    assert!(c.settings.project("/work/c").is_some());

    fs::write(
        &c.path,
        r#"{"prefs":{"mode":"bypass"},"projects":[{"folder":"/work","mode":"Bypass"}]}"#,
    )?;
    c.sync(&local, &local, ConfigAction::Read);
    assert!(c.notice.is_empty());
    let base = c.settings.clone();
    assert_eq!(base.prefs.mode, Mode::Ask);
    assert_eq!(base.projects[0].mode, Some(Mode::Ask));
    let mut local = base.clone();
    local.prefs.allow_bypass = true;
    c.sync(&base, &local, ConfigAction::Save);
    assert_eq!(c.settings, local);
    let base = local.clone();
    local.prefs.mode = Mode::Bypass;
    local.projects[0].mode = Some(Mode::Bypass);
    c.sync(&base, &local, ConfigAction::Save);
    assert_eq!(c.settings, local);
    Ok(())
}

#[test]
fn rows_of_unknown_agents_stay_in_the_file_when_their_list_changes() -> io::Result<()> {
    let temp = TempDir::new()?;
    fs::write(
        format!("{}/config.json", temp.0),
        r#"{"agents":["claude","NewAgent"],"accounts":[{"id":5,"agent":"newagent","name":"Work"}],"choices":[{"agent":"newagent","model":"m1"},{"agent":"codex","model":"m2"}],"workflows":[{"name":"New","steps":[{"id":1,"agent":"newagent"}]}]}"#,
    )?;
    let mut c = load_config(&temp.0, &[]);
    assert_eq!(
        c.notice,
        "config.json: agents, accounts, choices, workflows are not valid"
    );
    let base = c.settings.clone();
    assert_eq!(base.agents, [Agent::Claude]);
    assert_eq!(base.choices.len(), 1);
    let mut local = base.clone();
    local.turn(Agent::Codex, true);
    local.add_account(Agent::Codex, 9);
    local.choices.clear();
    local.workflows.push(Workflow::default());
    c.sync(&base, &local, ConfigAction::Save);
    assert_eq!(c.settings, local);
    let raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(&c.path)?)?;
    assert_eq!(
        raw["agents"],
        serde_json::json!(["claude", "codex", "NewAgent"])
    );
    assert_eq!(raw["accounts"][1]["name"], "Work");
    assert_eq!(raw["choices"][0]["model"], "m1");
    assert_eq!(raw["workflows"][1]["name"], "New");
    Ok(())
}

#[test]
fn added_agents_are_read_only_when_nothing_mistakes_them_for_another() -> serde_json::Result<()> {
    let mut notice = String::new();
    let mut read = |rows: &str| {
        let text = format!(
            r#"{{"agents":["claude","Custom7"],"accounts":[{{"id":5,"agent":"codex","name":"Work"}}],"custom_agents":{rows}}}"#
        );
        read_config(&serde_json::from_str(&text)?, &mut notice)
    };
    let s = read(r#"[{"id":7,"name":"Goose","command":"goose acp"}]"#)?;
    assert_eq!(s.agents, [Agent::Claude, Agent::Custom(7)]);
    assert_eq!(s.custom_agents[0].command, "goose acp");
    assert_eq!(serde_json::to_value(&s)?["agents"][1], "custom7");
    for row in [
        r#"{"id":5,"name":"Goose","command":"goose"}"#,
        r#"{"id":7,"name":"claude","command":"goose"}"#,
        r#"{"id":7,"name":"Goose","command":"'goose"}"#,
        r#"{"id":7,"name":"Goose","command":"goose"},{"id":7,"name":"Two","command":"two"}"#,
    ] {
        assert!(read(&format!("[{row}]"))?.custom_agents.is_empty(), "{row}");
    }
    assert_eq!(notice, "config.json: custom_agents is not valid");
    Ok(())
}

#[test]
fn restoration_keeps_the_changes_made_while_the_file_was_invalid() -> io::Result<()> {
    let temp = TempDir::new()?;
    let mut c = load_config(&temp.0, &[]);
    let base = c.settings.clone();
    let mut local = base.clone();
    local.prefs.theme = Theme::Dark;
    fs::write(&c.path, "{")?;
    c.sync(&base, &local, ConfigAction::Save);
    assert!(c.blocked);
    c.sync(&base, &local, ConfigAction::Restore);
    assert_eq!(c.settings, local);
    assert_eq!(load_config(&temp.0, &[]).settings, local);
    Ok(())
}

#[test]
fn one_invalid_row_neither_hides_nor_deletes_the_other_rows() -> io::Result<()> {
    let temp = TempDir::new()?;
    fs::write(
        format!("{}/config.json", temp.0),
        r#"{"servers":[{"name":"a","command":"x"},{"name":"b","env":"TOKEN"},7],"accounts":[{"id":5,"agent":"codex","name":"Work"},{"id":0,"agent":"codex","name":"Zero"}],"custom_agents":[{"id":7,"name":"Goose","command":"goose"},{"id":8,"name":"goose","command":"two"}]}"#,
    )?;
    let mut c = load_config(&temp.0, &[]);
    let base = c.settings.clone();
    assert_eq!(base.servers.len(), 1);
    assert_eq!(base.accounts.len(), 1);
    assert_eq!(base.custom_agents.len(), 1);
    let mut local = base.clone();
    local.servers.push(Server {
        name: "c".into(),
        ..Server::default()
    });
    local.add_account(Agent::Codex, 9);
    local.custom_agents[0].command = "goose acp".into();
    c.sync(&base, &local, ConfigAction::Save);
    assert_eq!(c.settings, local);
    assert_eq!(load_config(&temp.0, &[]).settings, local);
    let raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(&c.path)?)?;
    assert_eq!(raw["servers"][2]["env"], "TOKEN");
    assert_eq!(raw["servers"][3], 7);
    assert_eq!(raw["accounts"][2]["name"], "Zero");
    assert_eq!(raw["custom_agents"][1]["command"], "two");
    Ok(())
}
