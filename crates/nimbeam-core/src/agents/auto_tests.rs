use super::agents_tests::send;
use crate::{test_dir::TempDir, *};
use std::{fs, path::Path};

fn project() -> TempDir {
    let dir = TempDir::new().unwrap();
    for folder in ["project/.git", "project/src", "outside"] {
        fs::create_dir_all(Path::new(&dir.0).join(folder)).unwrap()
    }
    fs::write(Path::new(&dir.0).join("outside/key"), "").unwrap();
    fs::write(Path::new(&dir.0).join("project/src/main.rs"), "").unwrap();
    dir
}

#[cfg(unix)]
#[test]
fn only_reading_commands_in_the_project_are_harmless() {
    let dir = project();
    let root = Path::new(&dir.0).join("project");
    std::os::unix::fs::symlink(Path::new(&dir.0).join("outside"), root.join("link")).unwrap();
    let harmless =
        |line: &str| Wish::Run(line.into(), String::new()).is_harmless(root.to_str().unwrap());
    for line in [
        "ls -la",
        "ls src/*.rs",
        r#"grep -rn "a\|b" src 2>/dev/null | head -5"#,
        "cd src && cat main.rs",
        "git --no-pager log --oneline -5",
        "git show HEAD~1:src/main.rs",
        "find . -name '*.rs' | sort | uniq -c",
        "sed -n '1,20p' src/main.rs",
    ] {
        assert!(harmless(line), "{line}")
    }
    for line in [
        "rm -rf src",
        "ls; rm x",
        "ls & rm x",
        "ls\nrm x",
        "ls > x",
        "ls $(rm x)",
        "cat `rm x`",
        r#"echo "$(rm x)""#,
        r#"echo "\"; rm x; echo "\"#,
        "cat ../outside/key",
        "cat link/key",
        "cat l*/key",
        "cat ~/key",
        "cat /etc/passwd",
        "cat .env",
        "cat .e*",
        "git show HEAD:.env",
        "grep -R key .",
        "grep -f/etc/passwd x",
        "cd .. && ls",
        "cd link && cat key",
        "cd src && git status",
        "find . -delete",
        "find . -exec rm {} +",
        "find *",
        "rg --pre=./x y",
        "sort -o x",
        "sed -i s/a/b/ src/main.rs",
        "sed -n 'w x' src/main.rs",
        "uniq a b",
        "git diff --output=x",
        "git -c core.pager=x log",
        "git push",
        "PATH=. ls",
        "./ls",
        "",
        "ls |",
        "echo 'a",
    ] {
        assert!(!harmless(line), "{line}")
    }
}

#[cfg(windows)]
#[test]
fn only_reading_commands_in_the_project_are_harmless_on_windows() {
    let dir = project();
    let root = Path::new(&dir.0).join("project");
    let harmless =
        |line: &str| Wish::Run(line.into(), String::new()).is_harmless(root.to_str().unwrap());
    let inside = format!("type \"{}\"", root.join("src/main.rs").display());
    for line in [
        "dir",
        "dir /b src",
        r"type src\main.rs",
        "Get-Content src/main.rs",
        "git status",
        "findstr /n main src/main.rs",
        &inside,
    ] {
        assert!(harmless(line), "{line}")
    }
    for line in [
        r"type ..\outside\key",
        r"type .\./.\./outside/key",
        r"type C:\Windows\win.ini",
        r"type \\server\share\x",
        "type C:main.rs",
        "type a,b",
        "echo %PATH%",
        "echo 'a & del x'",
        r#"echo "a & del x""#,
        r#"echo \" & del x & echo \""#,
        "dir & del x",
        "dir > x",
        "echo a^&del x",
        "del src",
    ] {
        assert!(!harmless(line), "{line}")
    }
    fs::write(root.join("git.cmd"), "").unwrap();
    assert!(!harmless("git status"));
    let edit = |path: &str| Wish::Edit(vec![path.into()]).is_harmless(root.to_str().unwrap());
    assert!(edit(r"src\new.rs"));
    for path in [
        "git.bat",
        ".git::$INDEX_ALLOCATION/config",
        "src/a.",
        ".GIT/config",
    ] {
        assert!(!edit(path), "{path}")
    }
}

#[test]
fn only_edits_of_ordinary_files_in_the_project_are_harmless() {
    let dir = project();
    let root = Path::new(&dir.0).join("project");
    let harmless = |path: &str| Wish::Edit(vec![path.into()]).is_harmless(root.to_str().unwrap());
    assert!(harmless("src/main.rs") && harmless("new/folder/a.rs"));
    assert!(harmless(root.join("src/main.rs").to_str().unwrap()));
    let outside = Path::new(&dir.0).join("outside/key");
    let paths = [
        "../outside/key",
        outside.to_str().unwrap(),
        "~/x",
        "",
        ".",
        ".git/config",
        "src/.env",
        ".vscode/tasks.json",
        "HEAD",
    ];
    for path in paths {
        assert!(!harmless(path), "{path}")
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(Path::new(&dir.0).join("none"), root.join("lost")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("key")).unwrap();
        assert!(!harmless("lost") && !harmless("key"));
    }
    let home = crate::runtime::locate::home_dir().unwrap();
    assert!(!Wish::Edit(vec!["x".into()]).is_harmless(&home));
}

#[test]
fn a_request_tells_its_wish_only_where_nimbeam_judges() {
    let wish = |agent, mode, call: &str| {
        let mut j = job(agent);
        j.mode = mode;
        decode(&mut j, r#"{"id":2,"result":{"sessionId":"s"}}"#);
        let options =
            r#"[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]"#;
        let line = format!(
            r#"{{"id":9,"method":"session/request_permission","params":{{"toolCall":{call},"options":{options}}}}}"#
        );
        match decode(&mut j, &line).pop() {
            Some(Event::Ask(ask)) => ask.wish,
            other => panic!("{other:?}"),
        }
    };
    let run = Some(Wish::Run("ls".into(), String::new()));
    let call = r#"{"toolCallId":"t","kind":"execute","title":"ls","rawInput":{"command":"ls","description":"x"}}"#;
    assert_eq!(wish(Agent::OpenCode, Mode::Auto, call), run);
    assert_eq!(wish(Agent::OpenCode, Mode::Ask, call), None);
    let more = call.replace("description", "env");
    assert_eq!(wish(Agent::OpenCode, Mode::Auto, &more), None);
    let call = r#"{"toolCallId":"t","kind":"execute","title":"ls","content":[],"locations":[]}"#;
    assert_eq!(wish(Agent::Gemini, Mode::Auto, call), run);
    assert_eq!(wish(Agent::OpenCode, Mode::Auto, call), None);
    let call = r#"{"toolCallId":"t","kind":"other","title":"apply_patch","rawInput":{"input":"*** Begin Patch\n*** Update File: a\n*** Move to: b\n@@\n-x\n+y\n*** End Patch"}}"#;
    let edit = Some(Wish::Edit(vec!["a".into(), "b".into()]));
    assert_eq!(wish(Agent::DeepSeek, Mode::Auto, call), edit);
    let gone = call.replace("Update File", "Delete File");
    assert_eq!(wish(Agent::DeepSeek, Mode::Auto, &gone), None);
}

#[test]
fn pi_tells_its_wish_in_auto_mode() {
    let line = r#"{"type":"extension_ui_request","id":"a","method":"confirm","title":"nimbeam:bash","message":"{\"command\":\"ls\"}"}"#;
    let mut j = job(Agent::Pi);
    for (mode, known) in [(Mode::Ask, false), (Mode::Auto, true)] {
        j.mode = mode;
        let events = decode(&mut j, line);
        let Some(Event::Ask(ask)) = events.last() else {
            panic!()
        };
        assert_eq!(ask.wish.is_some(), known);
        let reply = (Agent::Pi.profile().reply)(ask.clone(), Answer::Allow);
        assert!(send(&Event::Send(reply)).contains("true"));
    }
}
