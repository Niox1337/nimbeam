use super::{locate::*, login::*, sign_in::sign_in_script};
use std::path::PathBuf;

#[test]
fn only_absolute_path_entries_between_the_login_markers_are_searched() {
    let text = format!(
        "Welcome\n/ignore\n{PATH_BEGIN}\n:/opt/node bin::.:tools:/usr/bin:\n{PATH_END}\n/ignore/too\n"
    );
    let path = login_path(&text, Some("/first"), true);
    assert_eq!(
        posix_dirs(path.as_deref(), None),
        [
            "/first",
            "/opt/node bin",
            "/usr/bin",
            "/opt/homebrew/bin",
            "/usr/local/bin"
        ]
        .map(PathBuf::from)
    );
    assert_eq!(
        login_path(&text, Some("/usr/bin:/bin:/usr/sbin:/sbin"), true).as_deref(),
        Some("/opt/node bin:/usr/bin:/usr/bin:/bin:/usr/sbin:/sbin")
    );
    assert_eq!(
        login_path(&text, Some("/home/me/.local/bin:/usr/bin"), false).as_deref(),
        Some("/opt/node bin:/usr/bin:/home/me/.local/bin:/usr/bin")
    );
    assert!(login_path(&format!("\n{PATH_BEGIN}\n/unfinished\n"), None, true).is_none());
    assert!(
        login_path(
            &format!("\n{PATH_BEGIN}\n/bin\n/extra\n{PATH_END}\n"),
            None,
            true
        )
        .is_none()
    );
}

#[test]
fn programs_are_searched_in_the_folders_of_a_windows_user() {
    assert_eq!(
        windows_dirs(
            &[
                r#"C:\Windows;.;"C:\Git;1\cmd""#,
                r"c:\windows;C:\Users\Ann Lee\AppData\Local\pnpm"
            ],
            Some(r"C:\Users\Ann Lee"),
            Some(r"C:\Users\Ann Lee\AppData\Roaming"),
            Some(r"C:\Users\Ann Lee\AppData\Local")
        ),
        [
            r"C:\Windows",
            r"C:\Git;1\cmd",
            r"C:\Users\Ann Lee\AppData\Local\pnpm",
            r"C:\Users\Ann Lee\.local\bin",
            r"C:\Users\Ann Lee\.bun\bin",
            r"C:\Users\Ann Lee\.fnm\aliases\default",
            r"C:\Users\Ann Lee\AppData\Roaming\npm",
            r"C:\Users\Ann Lee\AppData\Roaming\fnm\aliases\default",
            r"C:\Users\Ann Lee\AppData\Local\agy\bin",
            r"C:\Users\Ann Lee\AppData\Local\Volta\bin",
            r"C:\Users\Ann Lee\AppData\Local\pnpm",
            r"C:\Users\Ann Lee\AppData\Local\pnpm\bin",
            r"C:\Users\Ann Lee\AppData\Local\mise\shims"
        ]
        .map(PathBuf::from)
    );
    assert!(is_path_entry(true, r"Path=C:\Windows") && !is_path_entry(true, "PATHEXT=.EXE"));
    assert!(is_path_entry(false, "PATH=/bin") && !is_path_entry(false, "Path=/bin"));
}

#[test]
fn a_batch_file_gets_its_words_quoted_and_never_one_that_could_end_the_quotes() {
    assert_eq!(
        batch_line(
            r"C:\a b\claude.cmd",
            &["-p", "Bash,Edit", "a&b"].map(String::from)
        )
        .ok()
        .as_deref(),
        Some(r#""C:\a b\claude.cmd" "-p" "Bash,Edit" "a&b""#)
    );
    for bad in ["x\" & calc", "%PATH%", "a\nb"] {
        assert!(batch_line("claude.cmd", &[bad.into()]).is_err())
    }
}

#[test]
fn a_sign_in_script_keeps_every_sign_of_a_path_as_it_is() {
    let script = sign_in_script(
        "/my tools/it's $HOME/kimi",
        &["login"],
        &["/a b", "/c"],
        "export X='/y'\n",
    );
    assert_eq!(
        script,
        "#!/bin/sh\nexport PATH='/a b:/c'\nexport X='/y'\ncd\nexec '/my tools/it'\\''s $HOME/kimi' 'login'\n"
    );
}
