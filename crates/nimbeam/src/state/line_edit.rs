use super::document::{Document, Position, Selection, split_rows};
use ropey::Rope;
use winc_core::{Selection as Range, Transaction, edit, edit::EditOptions, indent};

/// A command that changes whole lines or follows their indentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEdit {
    Enter,
    Tab,
    Outdent,
    Comment,
    Move { down: bool },
    Copy { down: bool },
    Delete,
}
/// The text of one indentation step, the line comment and the block comment.
type Style = (
    &'static str,
    Option<&'static str>,
    Option<(&'static str, &'static str)>,
);
fn style(language: &str) -> Style {
    let c = (Some("// "), Some(("/*", "*/")));
    let (step, (line, block)) = match language {
        "" | "plain" => ("\t", (None, None)),
        "go" => ("\t", c),
        "make" => ("\t", (Some("# "), None)),
        "ts" | "tsx" | "js" | "jsx" | "dart" | "scala" => ("  ", c),
        "rb" | "yaml" | "bash" | "fish" | "elixir" | "nix" => ("  ", (Some("# "), None)),
        "json" => ("  ", (None, None)),
        "css" => ("  ", (None, Some(("/*", "*/")))),
        "scss" | "sass" => ("  ", c),
        "html" | "xml" | "svg" | "md" => ("  ", (None, Some(("<!--", "-->")))),
        "vue" | "svelte" | "astro" => ("  ", (None, Some(("<!--", "-->")))),
        "py" | "toml" | "docker" | "cmake" | "perl" | "r" | "julia" | "powershell" | "just"
        | "gitignore" | "dotenv" => ("    ", (Some("# "), None)),
        "sql" | "lua" | "haskell" | "elm" => ("    ", (Some("-- "), None)),
        "ini" | "asm" | "clojure" | "lisp" | "scheme" => ("  ", (Some("; "), None)),
        "tex" | "erlang" | "matlab" => ("  ", (Some("% "), None)),
        "rs" | "c" | "cpp" | "objc" | "objcpp" | "java" | "kt" | "swift" | "cs" | "php" | "zig"
        | "groovy" | "glsl" | "wgsl" | "hlsl" | "proto" | "v" | "odin" | "solidity" => ("    ", c),
        _ => ("    ", (None, None)),
    };
    (step, line, block)
}

impl Document {
    /// Changes the lines of the selection in one step of the undo history.
    pub fn edit_lines(&mut self, command: LineEdit, language: &str) {
        let (step, line_comment, block_comment) = style(language);
        let text = Rope::from_str(&self.lines.concat());
        let place = |p: Position| {
            let before: usize = self.lines[..p.row].iter().map(String::len).sum();
            text.byte_to_char(before + p.col)
        };
        let selection = Range::new(place(self.sel.anchor), place(self.sel.caret));
        let step = indent::detect(&text).map_or(step, |found| found.unit());
        let prose = matches!(language, "" | "plain" | "md");
        let options = EditOptions {
            tab_width: 4,
            indent_unit: step,
            line_ending: self.newline(),
            indent_after: match language {
                _ if prose => &[],
                "py" => &['{', '(', '[', ':'],
                _ => &['{', '(', '['],
            },
            tag_indent: matches!(language, "html" | "xml" | "vue" | "svelte" | "astro"),
            line_comment,
            block_comment,
            single_quote_string: language != "rs",
            brackets: None,
        };
        let done = match command {
            LineEdit::Enter => Some(edit::newline(&text, selection, &options)),
            LineEdit::Tab => Some(edit::indent(&text, selection, &options)),
            LineEdit::Outdent => edit::outdent(&text, selection, &options),
            LineEdit::Comment => edit::toggle_comment(&text, selection, &options),
            LineEdit::Move { down } => edit::move_lines(&text, selection, down),
            LineEdit::Copy { down } => Some(edit::copy_lines(&text, selection, down, &options)),
            LineEdit::Delete => edit::delete_lines(&text, selection),
        };
        if let Some(done) = done {
            self.take_over(text, &done)
        }
    }
    fn take_over(&mut self, mut text: Rope, done: &Transaction) {
        done.apply(&mut text);
        let rows = split_rows(&text.to_string());
        let pairs = self.lines.iter().zip(&rows);
        let head = pairs.take_while(|(a, b)| a == b).count();
        let room = self.lines.len().min(rows.len()) - head;
        let pairs = self.lines.iter().rev().zip(rows.iter().rev());
        let tail = pairs.take(room).take_while(|(a, b)| a == b).count();
        let place = |at: usize| {
            let mut col = text.char_to_byte(at);
            for (row, line) in rows.iter().enumerate() {
                if col < line.len() || row + 1 == rows.len() {
                    return Position { row, col };
                }
                col -= line.len()
            }
            Position::default()
        };
        let after = Selection {
            anchor: place(done.after.anchor),
            caret: place(done.after.head),
        };
        let start = |row| Position { row, col: 0 };
        let end = if tail > 0 {
            start(self.lines.len() - tail)
        } else {
            self.last()
        };
        if head < self.lines.len() {
            let added = rows[head..rows.len() - tail].concat();
            self.replace(start(head), end, &added, None, false)
        }
        self.settle_at(after)
    }
}

#[cfg(test)]
#[test]
fn line_commands_keep_the_text_around_them_and_are_undone_in_one_step() {
    use super::document::document;
    use crate::file_language;
    let run = |source: &str, at: [(usize, usize); 2], command, path: &str| {
        let mut d = document(source);
        let [a, b] = at.map(|(row, col)| Position { row, col });
        d.go(a, false);
        d.go(b, true);
        let before = d.sel;
        d.edit_lines(command, file_language(path));
        let out = (d.text(), (d.sel.caret.row, d.sel.caret.col));
        d.history(false);
        assert_eq!(d.text(), source);
        assert_eq!(d.sel, before);
        d.history(true);
        assert_eq!(d.text(), out.0);
        out
    };
    let rust = "fn 名() {\r\n    a();\r\n}\r\n";
    let cases = [
        (
            rust,
            [(0, 10); 2],
            LineEdit::Enter,
            "a.rs",
            "fn 名() {\r\n    \r\n    a();\r\n}\r\n",
            (1, 4),
        ),
        (
            rust,
            [(1, 4); 2],
            LineEdit::Comment,
            "a.rs",
            "fn 名() {\r\n    // a();\r\n}\r\n",
            (1, 7),
        ),
        (
            rust,
            [(1, 0), (2, 1)],
            LineEdit::Tab,
            "a.rs",
            "fn 名() {\r\n        a();\r\n    }\r\n",
            (2, 5),
        ),
        (
            rust,
            [(1, 6); 2],
            LineEdit::Outdent,
            "a.rs",
            "fn 名() {\r\na();\r\n}\r\n",
            (1, 2),
        ),
        (
            "a\nb",
            [(1, 1); 2],
            LineEdit::Move { down: false },
            "a.txt",
            "b\na",
            (0, 1),
        ),
        (
            "a\nb",
            [(1, 0); 2],
            LineEdit::Copy { down: true },
            "a.txt",
            "a\nb\nb",
            (2, 0),
        ),
        ("a\nb", [(1, 0); 2], LineEdit::Delete, "a.txt", "a", (0, 0)),
        ("a", [(0, 1); 2], LineEdit::Tab, "a.go", "a\t", (0, 2)),
    ];
    for (source, at, command, path, text, caret) in cases {
        assert_eq!(
            run(source, at, command, path),
            (text.into(), caret),
            "{command:?}"
        );
    }
}
