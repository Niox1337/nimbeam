use super::*;
use nimbeam_locale::mark;

const WORKSPACE: &str = mark!("Workspace");
const THREADS: &str = mark!("Threads");
const PROMPT: &str = mark!("Prompt");
const FIND: &str = mark!("Find and files");
const MENUS: &str = mark!("Menus");
const SETTINGS: &str = mark!("Settings");

pub(super) fn bindings(raw: &Value, cmd: bool) -> Bindings {
    use ShortcutScope::*;
    let mut b = Bindings::default();
    let mut add = |group: &str, scope, id: &str, label: &str, standard: &str| {
        b.add(raw, group, scope, id, label, standard)
    };
    add(
        WORKSPACE,
        Window,
        "new_thread",
        mark!("New thread"),
        "mod+n",
    );
    add(
        WORKSPACE,
        Window,
        "search",
        mark!("Search threads"),
        "mod+k",
    );
    add(WORKSPACE, Window, "settings", mark!("Settings"), "mod+,");
    add(
        WORKSPACE,
        Window,
        "toggle_sidebar",
        mark!("Show or hide sidebar"),
        "mod+b",
    );
    add(
        WORKSPACE,
        Window,
        "toggle_terminal",
        mark!("Show or hide terminal"),
        "ctrl+`",
    );
    add(WORKSPACE, Window, "settings_usage", mark!("Usage"), "");
    add(
        WORKSPACE,
        Window,
        "settings_workflows",
        mark!("Workflows"),
        "",
    );
    add(
        WORKSPACE,
        Window,
        "settings_routines",
        mark!("Routines"),
        "",
    );
    add(WORKSPACE, Window, "toggle_theme", mark!("Switch theme"), "");
    add(
        WORKSPACE,
        Window,
        "close_or_stop",
        mark!("Close or stop"),
        "escape",
    );
    add(
        THREADS,
        Window,
        "archive_thread",
        mark!("Archive thread"),
        "mod+shift+a",
    );
    add(
        THREADS,
        Window,
        "previous_thread",
        mark!("Previous thread"),
        "mod+shift+[",
    );
    add(
        THREADS,
        Window,
        "next_thread",
        mark!("Next thread"),
        "mod+shift+]",
    );
    add(
        THREADS,
        Window,
        "previous_tab",
        mark!("Previous tab"),
        "ctrl+shift+tab",
    );
    add(THREADS, Window, "next_tab", mark!("Next tab"), "ctrl+tab");
    add(THREADS, Window, "close_tab", mark!("Close tab"), "mod+w");
    add(
        THREADS,
        Window,
        "reopen_tab",
        mark!("Reopen closed tab"),
        "mod+shift+t",
    );
    add(
        THREADS,
        Window,
        "next_question",
        mark!("Next question"),
        "mod+shift+j",
    );
    add(
        THREADS,
        Window,
        "allow",
        mark!("Allow request"),
        "mod+shift+y",
    );
    add(
        THREADS,
        Window,
        "deny",
        mark!("Deny request"),
        "mod+shift+n",
    );
    for n in 1..=9 {
        add(
            THREADS,
            Window,
            &format!("open_thread_{n}"),
            &format!("Open thread {n}"),
            &format!("mod+{n}"),
        );
    }
    add(THREADS, Window, "undo", mark!("Undo"), "mod+z");
    add(THREADS, Window, "settle", mark!("Settle"), "");
    add(THREADS, Window, "snooze", mark!("Snooze"), "");
    add(THREADS, Window, "stop", mark!("Stop"), "");
    add(THREADS, Window, "changes", mark!("Changes"), "");
    add(THREADS, Window, "files", mark!("Folder actions"), "");
    add(
        THREADS,
        Transcript,
        "copy",
        mark!("Copy selected text"),
        "mod+c",
    );
    add(
        THREADS,
        Window,
        "copy_last_reply",
        mark!("Copy last reply"),
        "",
    );
    add(
        PROMPT,
        Prompt,
        "send",
        mark!("Send"),
        if cmd { "mod+enter" } else { "enter mod+enter" },
    );
    let prefix = if cmd { "enter " } else { "" };
    let lines = format!(
        "{prefix}shift+enter alt+enter mod+shift+enter shift+alt+enter mod+alt+shift+enter {OTHER}+shift+enter {OTHER}+alt+enter {OTHER}+alt+shift+enter mod+{OTHER}+shift+enter mod+{OTHER}+alt+enter mod+{OTHER}+alt+shift+enter"
    );
    add(PROMPT, Prompt, "new_line", mark!("New line"), &lines);
    add(
        PROMPT,
        Prompt,
        "send_background",
        mark!("Send in background"),
        "mod+alt+enter",
    );
    add(
        PROMPT,
        Prompt,
        "ask_aside",
        mark!("Ask on the side"),
        "mod+shift+b",
    );
    add(
        PROMPT,
        Prompt,
        "next_mode",
        mark!("Next permission mode"),
        "shift+tab",
    );
    add(
        PROMPT,
        Prompt,
        "previous_prompt",
        mark!("Previous prompt"),
        "up",
    );
    add(PROMPT, Prompt, "next_prompt", mark!("Next prompt"), "down");
    add(
        PROMPT,
        Window,
        "model_menu",
        mark!("Model and effort"),
        "mod+shift+m",
    );
    add(PROMPT, Window, "orchestra", mark!("Orchestra"), "");
    add(PROMPT, Window, "attach", mark!("Attach files"), "");
    add(PROMPT, Window, "cue", mark!("Cue"), "");
    add(FIND, Shared, "find", mark!("Find in thread"), "mod+f");
    add(FIND, Shared, "find_next", mark!("Next match"), "mod+g");
    add(
        FIND,
        Shared,
        "find_previous",
        mark!("Previous match"),
        "mod+shift+g",
    );
    add(
        FIND,
        Shared,
        "open_editor",
        mark!("Open in editor"),
        "mod+o",
    );
    add(FIND, File, "save", mark!("Save"), "mod+s");
    add(FIND, File, "close_file", mark!("Close file"), "mod+w");
    add(
        FIND,
        File,
        "file_toolbar",
        mark!("Focus file toolbar"),
        "ctrl+tab",
    );
    add(
        FIND,
        Changes,
        "page_up",
        mark!("Previous page of changes"),
        "pageup",
    );
    add(
        FIND,
        Changes,
        "page_down",
        mark!("Next page of changes"),
        "pagedown",
    );
    add(
        FIND,
        Field,
        "field_confirm",
        mark!("Confirm field or find next"),
        "enter",
    );
    add(
        FIND,
        Field,
        "field_previous",
        mark!("Find previous in field"),
        "shift+enter",
    );
    add(MENUS, Menu, "menu_expand", mark!("Open submenu"), "right");
    add(MENUS, Menu, "menu_next", mark!("Next control"), "tab");
    add(
        MENUS,
        Menu,
        "menu_previous",
        mark!("Previous control"),
        "shift+tab",
    );
    add(MENUS, Menu, "menu_up", mark!("Move up"), "up");
    add(MENUS, Menu, "menu_down", mark!("Move down"), "down");
    add(
        MENUS,
        Menu,
        "menu_page_up",
        mark!("Previous results"),
        "pageup",
    );
    add(
        MENUS,
        Menu,
        "menu_page_down",
        mark!("Next results"),
        "pagedown",
    );
    add(MENUS, Menu, "menu_first", mark!("First result"), "home");
    add(MENUS, Menu, "menu_last", mark!("Last result"), "end");
    add(MENUS, Menu, "menu_open", mark!("Open result"), "enter");
    add(
        SETTINGS,
        Window,
        "settings_general",
        mark!("Settings / General"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_appearance",
        mark!("Settings / Appearance"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_agents",
        mark!("Settings / Agents"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_threads",
        mark!("Settings / Threads"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_prompts",
        mark!("Settings / Prompts"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_servers",
        mark!("Settings / MCP servers"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_phones",
        mark!("Settings / Devices"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_network",
        mark!("Settings / Network"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_shortcuts",
        mark!("Settings / Shortcuts"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_storage",
        mark!("Settings / Storage"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_archive",
        mark!("Settings / Archive"),
        "",
    );
    add(
        SETTINGS,
        Window,
        "settings_about",
        mark!("Settings / About"),
        "",
    );
    if raw.as_object().is_none_or(|m| !m.is_empty()) {
        b.validate(raw);
    }
    b
}
