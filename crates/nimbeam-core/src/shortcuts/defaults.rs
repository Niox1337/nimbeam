use super::*;

pub(super) fn bindings(raw: &Value, cmd: bool) -> Bindings {
    use ShortcutScope::*;
    let mut b = Bindings::default();
    let mut add = |group: &str, scope, id: &str, label: &str, standard: &str| {
        b.add(raw, group, scope, id, label, standard)
    };
    add("Workspace", Window, "new_thread", "New thread", "mod+n");
    add("Workspace", Window, "search", "Search threads", "mod+k");
    add("Workspace", Window, "settings", "Settings", "mod+,");
    add(
        "Workspace",
        Window,
        "toggle_sidebar",
        "Show or hide sidebar",
        "mod+b",
    );
    add(
        "Workspace",
        Window,
        "toggle_terminal",
        "Show or hide terminal",
        "ctrl+`",
    );
    add("Workspace", Window, "toggle_theme", "Switch theme", "");
    add(
        "Workspace",
        Window,
        "close_or_stop",
        "Close or stop",
        "escape",
    );
    add(
        "Threads",
        Window,
        "archive_thread",
        "Archive thread",
        "mod+shift+a",
    );
    add(
        "Threads",
        Window,
        "previous_thread",
        "Previous thread",
        "mod+shift+[",
    );
    add(
        "Threads",
        Window,
        "next_thread",
        "Next thread",
        "mod+shift+]",
    );
    add(
        "Threads",
        Window,
        "next_question",
        "Next question",
        "mod+shift+j",
    );
    add("Threads", Window, "allow", "Allow request", "mod+shift+y");
    add("Threads", Window, "deny", "Deny request", "mod+shift+n");
    for n in 1..=9 {
        add(
            "Threads",
            Window,
            &format!("open_thread_{n}"),
            &format!("Open thread {n}"),
            &format!("mod+{n}"),
        );
    }
    add("Threads", Window, "undo", "Undo", "mod+z");
    add("Threads", Window, "settle", "Settle", "");
    add("Threads", Window, "snooze", "Snooze", "");
    add("Threads", Window, "stop", "Stop", "");
    add("Threads", Window, "changes", "Changes", "");
    add("Threads", Window, "files", "Folder actions", "");
    add("Threads", Transcript, "copy", "Copy selected text", "mod+c");
    add("Threads", Window, "copy_last_reply", "Copy last reply", "");
    add(
        "Prompt",
        Prompt,
        "send",
        "Send",
        if cmd { "mod+enter" } else { "enter mod+enter" },
    );
    let prefix = if cmd { "enter " } else { "" };
    let lines = format!(
        "{prefix}shift+enter alt+enter mod+shift+enter shift+alt+enter mod+alt+shift+enter {OTHER}+shift+enter {OTHER}+alt+enter {OTHER}+alt+shift+enter mod+{OTHER}+shift+enter mod+{OTHER}+alt+enter mod+{OTHER}+alt+shift+enter"
    );
    add("Prompt", Prompt, "new_line", "New line", &lines);
    add(
        "Prompt",
        Prompt,
        "send_background",
        "Send in background",
        "mod+alt+enter",
    );
    add(
        "Prompt",
        Prompt,
        "next_mode",
        "Next permission mode",
        "shift+tab",
    );
    add("Prompt", Prompt, "previous_prompt", "Previous prompt", "up");
    add("Prompt", Prompt, "next_prompt", "Next prompt", "down");
    add(
        "Prompt",
        Window,
        "model_menu",
        "Model and effort",
        "mod+shift+m",
    );
    add("Prompt", Window, "orchestra", "Orchestra", "");
    add("Prompt", Window, "attach", "Attach files", "");
    add("Prompt", Window, "cue", "Cue", "");
    add("Find and files", Shared, "find", "Find in thread", "mod+f");
    add("Find and files", Shared, "find_next", "Next match", "mod+g");
    add(
        "Find and files",
        Shared,
        "find_previous",
        "Previous match",
        "mod+shift+g",
    );
    add(
        "Find and files",
        Shared,
        "open_editor",
        "Open in editor",
        "mod+o",
    );
    add("Find and files", File, "save", "Save", "mod+s");
    add("Find and files", File, "close_file", "Close file", "mod+w");
    add(
        "Find and files",
        File,
        "file_toolbar",
        "Focus file toolbar",
        if cfg!(target_os = "macos") {
            "ctrl+tab"
        } else {
            "cmd+tab"
        },
    );
    add(
        "Find and files",
        Changes,
        "page_up",
        "Previous page of changes",
        "pageup",
    );
    add(
        "Find and files",
        Changes,
        "page_down",
        "Next page of changes",
        "pagedown",
    );
    add(
        "Find and files",
        Field,
        "field_confirm",
        "Confirm field or find next",
        "enter",
    );
    add(
        "Find and files",
        Field,
        "field_previous",
        "Find previous in field",
        "shift+enter",
    );
    add("Menus", Menu, "menu_expand", "Open submenu", "right");
    add("Menus", Menu, "menu_next", "Next control", "tab");
    add(
        "Menus",
        Menu,
        "menu_previous",
        "Previous control",
        "shift+tab",
    );
    add("Menus", Menu, "menu_up", "Move up", "up");
    add("Menus", Menu, "menu_down", "Move down", "down");
    add("Menus", Menu, "menu_page_up", "Previous results", "pageup");
    add("Menus", Menu, "menu_page_down", "Next results", "pagedown");
    add("Menus", Menu, "menu_first", "First result", "home");
    add("Menus", Menu, "menu_last", "Last result", "end");
    add("Menus", Menu, "menu_open", "Open result", "enter");
    add(
        "Settings",
        Window,
        "settings_general",
        "Settings / General",
        "",
    );
    add(
        "Settings",
        Window,
        "settings_appearance",
        "Settings / Appearance",
        "",
    );
    add(
        "Settings",
        Window,
        "settings_agents",
        "Settings / Agents",
        "",
    );
    add("Settings", Window, "settings_usage", "Settings / Usage", "");
    add(
        "Settings",
        Window,
        "settings_prompts",
        "Settings / Prompts",
        "",
    );
    add(
        "Settings",
        Window,
        "settings_workflows",
        "Settings / Workflows",
        "",
    );
    add(
        "Settings",
        Window,
        "settings_servers",
        "Settings / MCP servers",
        "",
    );
    add(
        "Settings",
        Window,
        "settings_notifications",
        "Settings / Notifications",
        "",
    );
    add(
        "Settings",
        Window,
        "settings_shortcuts",
        "Settings / Shortcuts",
        "",
    );
    add(
        "Settings",
        Window,
        "settings_archive",
        "Settings / Archive",
        "",
    );
    add("Settings", Window, "settings_about", "Settings / About", "");
    if raw.as_object().is_none_or(|m| !m.is_empty()) {
        b.validate(raw);
    }
    b
}
