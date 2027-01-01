use crate::settings_tool::parse_settings;
use crate::*;
use serde_json::{Value, json};

fn settings() -> Settings {
    let flow = json!({"name":"Old","steps":[{"id":1,"agent":"claude","instructions":"Look"}]});
    let start = json!({
        "agents": ["claude", "codex"],
        "prefs": {"text_size": 16},
        "workflows": [flow]
    });
    crate::config::read_config(&start, &mut String::new()).unwrap()
}

fn flow(links: Value) -> Value {
    json!({"workflows":[{"name":"New","steps":[
        {"id":1,"name":"Build","agent":"codex"},
        {"id":2,"name":"Check","agent":"claude","x":264}
    ],"links":links}]})
}

#[test]
fn a_change_keeps_what_it_does_not_name_and_shows_the_rest_to_the_user() {
    let s = settings();
    let change = flow(json!([{"from":1,"to":2},{"from":2,"to":1,"rounds":3}]));
    let (next, text) = propose_settings(&s, &change).unwrap();
    assert_eq!(next.workflows[0], s.workflows[0]);
    assert_eq!((next.workflows.len(), next.prefs.text_size), (2, 16));
    assert!(text.starts_with("Add workflows \"New\"") && text.contains("rounds: 3"));

    let change = json!({
        "prefs": {"text_size": null, "theme": "dark"},
        "servers": [{"name":"db","command":"npx db"}],
        "workflows": [{"name":"Old","remove":true}]
    });
    let (next, text) = propose_settings(&next, &change).unwrap();
    assert_eq!(next.workflows.len(), 1);
    assert_eq!(next.workflows[0].name, "New");
    assert_eq!(next.prefs.text_size, Prefs::default().text_size);
    for part in [
        "prefs.text_size: 16 → 14",
        "command: npx db",
        "Remove workflows \"Old\"",
    ] {
        assert!(text.contains(part), "{text}");
    }
    let same = propose_settings(&s, &json!({"prefs":{"text_size":16}}));
    assert_eq!(same.unwrap(), (s, String::new()));
}

#[test]
fn an_approved_change_only_applies_while_it_does_what_was_shown() {
    let shown = settings();
    let change = json!({"prefs":{"theme":"dark"},"custom_agents":[]});
    let mut now = shown.clone();
    now.instructions = "Be brief".into();
    assert!(still_fits(&shown, &now, &change));
    now.prefs.text_size = 18;
    assert!(!still_fits(&shown, &now, &change));

    // A list that is replaced as a whole does not show what it held before.
    let change = json!({"agents":["claude"]});
    let mut now = shown.clone();
    now.agents.push(Agent::Gemini);
    assert!(!still_fits(&shown, &now, &change));
}

#[test]
fn a_change_that_would_not_work_is_refused_with_the_reason() {
    let mut s = settings();
    for (change, reason) in [
        (json!({"prefs":{"allow_bypass":true}}), "allow_bypass"),
        (
            json!({"prefs":{"computer_browsers":true}}),
            "computer_browsers",
        ),
        (json!({"prefs":{"proxy_hosts":["a@b"]}}), "proxy_hosts"),
        (json!({"prefs":{"them":"dark"}}), "prefs.them"),
        (json!({"prefs":{"confirm_quits":false}}), "confirm_quits"),
        (json!({"prefs":{"theme":"pink"}}), "theme"),
        (json!({"shortcuts":{"fly":"mod+j"}}), "fly"),
        (
            json!({"servers":[{"name":"nimbeam","command":"x"}]}),
            "nimbeam",
        ),
        (
            json!({"projects":[{"folder":"/a","mode":"bypass"}]}),
            "projects /a.mode",
        ),
        (json!({"workflows":[{"name":"Empty"}]}), "add a step"),
        (flow(json!([{"from":1,"to":9}])), "from 1 to 9"),
        (flow(json!([{"from":1,"to":2,"rounds":2}])), "from 1 to 2"),
        (
            flow(json!([{"from":1,"to":2},{"from":2,"to":1}])),
            "set the most rounds",
        ),
    ] {
        let why = propose_settings(&s, &change).unwrap_err();
        assert!(why.contains(reason), "{change}: {why}");
    }
    s.prefs.allow_bypass = true;
    for change in [
        json!({"prefs":{"mode":"Bypass"}}),
        json!({"projects":[{"folder":"/a","mode":"bYPaSs"}]}),
    ] {
        assert!(propose_settings(&s, &change).is_err());
    }
    s.prefs.mode = Mode::Bypass;
    s.set_project(Project {
        folder: "/a".into(),
        mode: Some(Mode::Ask),
        ..Default::default()
    });
    let inherit = json!({"projects":[{"folder":"/a","mode":null}]});
    assert!(propose_settings(&s, &inherit).is_err());
    let (next, _) = propose_settings(&s, &json!({"prefs":{"theme":"dark"}})).unwrap();
    assert_eq!(next.prefs.mode, Mode::Bypass);
}

#[test]
fn every_topic_is_explained() {
    let s = settings();
    let all = serde_json::to_value(&s).unwrap();
    for (topic, value) in all.as_object().unwrap() {
        let read = parse_settings(&json!({"read":topic}));
        assert_eq!(read, Ok(ServiceAction::ReadSettings(topic.clone())));
        let text = explain_settings(topic, &s, &[claude_models()], "", "");
        let (guide, _) = text.split_once("\nNow: ").unwrap();
        let (_, guide) = guide.split_once("\n\n").unwrap();
        assert!(!guide.is_empty(), "{topic}");
        for name in value.as_object().into_iter().flat_map(|v| v.keys()) {
            assert!(guide.contains(name), "{topic}.{name}");
        }
    }
    assert!(parse_settings(&json!({"change":"no object"})).is_err());
}

#[test]
fn an_agent_on_a_host_reads_and_changes_settings_without_this_computer() {
    let host = ssh_target("dev@box").unwrap();
    let far = remote_folder(&host, "/srv/app");
    let start = json!({
        "agents": ["claude"],
        "prefs": {"theme": "dark", "folder": "/Users/me/notes", "proxy": "http://127.0.0.1:7"},
        "projects": [{"folder": "/Users/me/secret"}, {"folder": far, "name": "App", "icon": "/Users/me/app.svg"}],
        "custom_agents": [{"id": 7, "name": "Mine", "command": "/Users/me/agent", "icon": "/Users/me/i.png"}],
        "servers": [{"name": "db", "command": "/Users/me/db"}],
        "pictures": {"background": "/Users/me/p.png"},
        "appearance": {"code_font": "/Users/me/f.ttf"}
    });
    let s = crate::config::read_config(&start, &mut String::new()).unwrap();
    for topic in start.as_object().unwrap().keys() {
        let text = explain_settings(topic, &s, &[], &far, "");
        for hidden in ["/Users/me", "127.0.0.1:7", "dev@box", "computer"] {
            assert!(!text.contains(hidden), "{topic}: {text}");
        }
    }
    let text = explain_settings("projects", &s, &[], &far, "");
    assert!(text.contains(r#""/srv/app""#), "{text}");

    let change = json!({
        "prefs": {"theme": "light"},
        "projects": [{"folder": "/srv/app", "name": "Shop"}]
    });
    let (next, _) = propose_settings(&s, &change_from(&far, change).unwrap()).unwrap();
    assert_eq!((next.prefs.theme, next.projects.len()), (Theme::Light, 2));
    assert!(
        next.projects
            .iter()
            .any(|p| p.folder == far && p.name == "Shop")
    );
    for change in [
        json!({"prefs": {"proxy": "off"}}),
        json!({"pictures": {"welcome": "/a.png"}}),
        json!({"projects": [{"folder": "~/app"}]}),
        json!({"projects": [{"folder": "/srv/app", "icon":"a.svg"}]}),
    ] {
        assert!(change_from(&far, change).is_err())
    }
}

#[test]
fn roadmap_patches_keep_rows_added_between_changes() {
    let patch = |s: &Settings, rows| {
        propose_settings(s, &json!({"projects":[{"folder":"/app", "roadmap":rows}]}))
            .unwrap()
            .0
    };
    let mut s = patch(
        &settings(),
        json!([{"text":"Login"},{"text":"Export","remove":true}]),
    );
    assert_eq!(s.projects[0].roadmap.len(), 1);
    let user = RoadmapRow {
        text: "Search".into(),
        done: false,
    };
    s.projects[0].roadmap.push(user.clone());
    let s = patch(&s, json!([{"text":"Login","done":true},{"text":"Export"}]));
    let rows = &s.projects[0].roadmap;
    assert_eq!(rows.len(), 3);
    assert!(rows[0].done);
    assert_eq!(rows[1], user);
    let s = patch(&s, json!([{"text":"Login","remove":true}]));
    assert_eq!(s.projects[0].roadmap, rows[1..]);
}
