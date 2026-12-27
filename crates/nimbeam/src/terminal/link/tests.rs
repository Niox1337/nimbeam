//! 终端链接的测试：`file://` 地址换成路径和位置，OSC 8 链接的范围和位置。

use super::*;

fn terminal(output: &str) -> TermTab {
    let mut term = winc_pty::Terminal::new(80, 2, 0);
    term.feed(output.as_bytes());
    let frame = term.take_frame().unwrap();
    let mut tab = TermTab::new(
        1,
        winc_pty::protocol::Size {
            cols: frame.cols,
            rows: frame.rows,
            ..Default::default()
        },
    );
    tab.apply(frame);
    for event in term.take_events() {
        if let winc_pty::protocol::Event::Link(id, uri) = event {
            tab.set_link(id, uri);
        }
    }
    tab
}

#[test]
fn osc8_links_span_their_text_and_take_the_nearby_position() {
    let at = |tab: &TermTab, col| link_at(tab, 0, col, None, false, &|_| false);
    let file = |path: &str, line, col| LinkTarget::File {
        path: PathBuf::from(path),
        line,
        col,
    };
    let tab = terminal("\x1b]8;;file:///w/a.rs\x07文e\u{301}\x1b[31m.rs\x1b]8;;\x07:42:5 x");
    for col in 0..11 {
        assert_eq!(
            at(&tab, col),
            Some((0, 11, file("/w/a.rs", Some(42), Some(5))))
        );
    }
    assert_eq!(at(&tab, 11), None);

    let tab = terminal("\x1b]8;;file:///w/a.rs\x07a.rs(42,5)\x1b]8;;\x07");
    assert_eq!(
        at(&tab, 0),
        Some((0, 10, file("/w/a.rs", Some(42), Some(5))))
    );
    let tab = terminal("\x1b]8;;file:///w/a.rs#L7\x07a.rs:42\x1b]8;;\x07");
    assert_eq!(at(&tab, 0), Some((0, 7, file("/w/a.rs", Some(7), None))));
    let tab = terminal("\x1b]8;;file:///w/notes%3A3\x07notes:3\x1b]8;;\x07");
    assert_eq!(at(&tab, 0), Some((0, 7, file("/w/notes:3", None, None))));

    let tab = terminal("\x1b]8;;file:///w/a.rs\x07a.rs\x1b]8;;file:///w/b.rs\x07:42\x1b]8;;\x07");
    assert_eq!(at(&tab, 0), Some((0, 4, file("/w/a.rs", None, None))));
    assert_eq!(at(&tab, 4), Some((4, 7, file("/w/b.rs", None, None))));

    let tab = terminal("\x1b]8;;https://example.com/\x07site\x1b]8;;\x07:42");
    let url = LinkTarget::Url("https://example.com/".into());
    assert_eq!(at(&tab, 0), Some((0, 4, url)));
    assert_eq!(at(&tab, 5), None);

    // Rejects non-http schemes in OSC 8 links.
    let tab = terminal("\x1b]8;;javascript:alert(1)\x07click\x1b]8;;\x07");
    assert_eq!(at(&tab, 0), None);
}

#[test]
fn wrapped_file_paths_parse_full_location_from_either_row() {
    let mut term = winc_pty::Terminal::new(24, 3, 0);
    term.feed(b"/home/user/project/src/deep/module/main.rs:12:3");
    let frame = term.take_frame().unwrap();
    let mut tab = TermTab::new(
        1,
        winc_pty::protocol::Size {
            cols: frame.cols,
            rows: frame.rows,
            ..Default::default()
        },
    );
    tab.apply(frame);
    let expected = LinkTarget::File {
        path: PathBuf::from("/home/user/project/src/deep/module/main.rs"),
        line: Some(12),
        col: Some(3),
    };
    let row0 = link_at(&tab, 0, 5, None, false, &|_| true);
    let row1 = link_at(&tab, 1, 5, None, false, &|_| true);
    assert_eq!(row0, Some((0, 24, expected.clone())));
    assert_eq!(row1, Some((0, 23, expected)));
}
