//! 位置识别的测试：常见编译器的 `文件:行:列` 写法、不误认时间与端口、格数而非字数。

use super::*;

fn found(text: &str) -> Vec<(String, usize, Option<usize>, String)> {
    let line = Line {
        text: text.into(),
        ..Line::default()
    };
    let mut all: Vec<_> = (0..text.chars().count())
        .filter_map(|col| location_across(&[&line], 0, col))
        .filter(|l| l.line.is_some())
        .collect();
    all.dedup();
    all.into_iter()
        .map(|l| {
            let cells: String = text.chars().skip(l.start).take(l.end - l.start).collect();
            (l.path, l.line.unwrap(), l.col, cells)
        })
        .collect()
}

#[test]
fn windows_paths_keep_the_drive_in_the_target_and_link_span() {
    for (text, path, line, col) in [
        (
            r"D:\work\src\main.rs:10:5",
            r"D:\work\src\main.rs",
            10,
            Some(5),
        ),
        ("C:/work/src/main.rs:10", "C:/work/src/main.rs", 10, None),
        (r"C:\work\Foo.cs(12,3)", r"C:\work\Foo.cs", 12, Some(3)),
        (r"C:\work\Makefile:12", r"C:\work\Makefile", 12, None),
    ] {
        assert_eq!(
            found(text),
            [(path.to_owned(), line, col, text.to_owned())],
            "{text}"
        );
    }
}

#[test]
fn urls_stop_at_unmatched_closers_and_cjk_punctuation() {
    let urls = |text: &str| -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        scan_urls(&chars).into_iter().map(|(_, _, u)| u).collect()
    };
    assert_eq!(
        urls("[docs](https://example.org/a_(b))see also"),
        ["https://example.org/a_(b)"]
    );
    assert_eq!(
        urls("Docs (https://example.org/guide)。下一步"),
        ["https://example.org/guide"]
    );
    assert_eq!(
        urls("https://example.org/a，https://example.org/b"),
        ["https://example.org/a", "https://example.org/b"]
    );
    assert_eq!(
        urls("http://[::1]:8080/a[0] and {https://example.org/x}y"),
        ["http://[::1]:8080/a[0]", "https://example.org/x"]
    );
}

#[test]
fn plain_paths_include_line_anchors_and_keep_closers_outside() {
    assert_eq!(
        found("Source (crates/nimbeam/src/terminal/link.rs#L74)"),
        [(
            "crates/nimbeam/src/terminal/link.rs".to_owned(),
            74,
            None,
            "crates/nimbeam/src/terminal/link.rs#L74".to_owned(),
        )]
    );
    assert_eq!(
        found("see src/a.rs#L12C5-L20C9."),
        [(
            "src/a.rs".to_owned(),
            12,
            Some(5),
            "src/a.rs#L12C5-L20C9".to_owned(),
        )]
    );
    assert!(found("README.md#heading-1").is_empty());
    assert!(found("README.md#1_intro").is_empty());
}
