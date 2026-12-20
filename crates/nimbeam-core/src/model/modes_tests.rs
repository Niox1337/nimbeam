use crate::*;
use serde_json::json;

#[test]
fn legacy_edit_flags_retain_their_permissions() -> serde_json::Result<()> {
    for (flag, mode) in [(false, Mode::ReadOnly), (true, Mode::Ask)] {
        let old = json!({"edits":flag});
        let thread: Thread = serde_json::from_value(
            json!({"id":1,"title":"Old","folder":"/work","conductor":"Claude","orchestra":false,"sessions":[],"seen":[],"entries":[],"score":[],"edits":flag}),
        )?;
        assert_eq!(thread.setup().mode, mode);
        assert_eq!(serde_json::from_value::<Setup>(old.clone())?.mode, mode);
        let prefs = serde_json::from_value::<Settings>(json!({"prefs":old}))?.prefs;
        assert_eq!(prefs.mode, mode);
        assert!(!prefs.allow_bypass);
    }
    Ok(())
}

#[test]
fn the_four_modes_select_the_claude_tools_and_codex_sandbox_on_start_and_resume()
-> serde_json::Result<()> {
    use crate::agents::{claude::claude_arguments, codex::codex_session};
    for (mode, claude, policy, reviewer, sandbox) in [
        (Mode::ReadOnly, "default", "never", "user", "read-only"),
        (
            Mode::Ask,
            "acceptEdits",
            "on-request",
            "user",
            "workspace-write",
        ),
        (
            Mode::Auto,
            "auto",
            "on-request",
            "auto_review",
            "workspace-write",
        ),
        (
            Mode::Bypass,
            "bypassPermissions",
            "never",
            "user",
            "danger-full-access",
        ),
    ] {
        let mut j = Job {
            seat: Seat {
                thread: 1,
                agent: Agent::Claude,
                ..Default::default()
            },
            prompt: "Say \"ok\"".into(),
            folder: "/work".into(),
            mode: serde_json::from_str(&serde_json::to_string(&mode)?)?,
            ..Default::default()
        };
        let args = claude_arguments(j.clone());
        assert_eq!(j.mode, mode);
        assert!(!args.iter().any(|a| a.contains("AskUserQuestion")));
        assert_eq!(
            args.iter().any(|a| a == "--disallowedTools"),
            mode == Mode::ReadOnly
        );
        let mut end = vec!["--permission-mode", claude];
        if mode == Mode::ReadOnly {
            end.extend(["--disallowedTools", "Bash,Edit,Write,NotebookEdit"]);
        }
        assert!(args.ends_with(&end.into_iter().map(String::from).collect::<Vec<_>>()));
        assert_eq!(
            args.iter()
                .any(|a| a == "--allow-dangerously-skip-permissions"),
            mode == Mode::Bypass
        );
        j.seat.agent = Agent::Codex;
        let fields = format!(
            r#""approvalPolicy":"{policy}","approvalsReviewer":"{reviewer}","sandbox":"{sandbox}""#
        );
        assert!(codex_session(&j).contains(&fields));
        j.session = "s".into();
        assert!(codex_session(&j).contains(&fields));
    }
    Ok(())
}
