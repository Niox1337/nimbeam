use limn::{Checkpoint, TokenKind};
use std::path::Path;

const LONGEST: usize = 2000;
const OPEN_LIMIT: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Pigment {
    Plain,
    Keyword,
    Type,
    Call,
    Literal,
    Number,
    Comment,
}
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub colour: Pigment,
}
/// What a line of code takes over from the lines above it.
#[derive(Clone, Debug, Default)]
pub struct LexState {
    checkpoint: Checkpoint,
    /// The start of a construct that is still open, from the line of the checkpoint on.
    open: String,
}

pub fn file_language(path: &str) -> &'static str {
    let path = Path::new(path);
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    match name {
        "Gemfile" | "Rakefile" => "rb",
        ".bashrc" | ".zshrc" | ".profile" => "bash",
        "Dockerfile" | "Containerfile" => "docker",
        "Makefile" | "makefile" | "GNUmakefile" => "make",
        "CMakeLists.txt" => "cmake",
        "Cargo.lock" => "toml",
        _ => language_name(extension),
    }
}
fn language_name(name: &str) -> &'static str {
    let name = if name.eq_ignore_ascii_case("blood") {
        "rs"
    } else {
        name
    };
    limn::lang::all().lookup(name).map_or("", |g| g.name())
}
fn pigment(kind: TokenKind) -> Pigment {
    match kind {
        TokenKind::Keyword | TokenKind::Section | TokenKind::Property => Pigment::Keyword,
        TokenKind::Type => Pigment::Type,
        TokenKind::Func => Pigment::Call,
        TokenKind::String | TokenKind::Escape | TokenKind::Inserted => Pigment::Literal,
        TokenKind::Number | TokenKind::Constant => Pigment::Number,
        TokenKind::Comment | TokenKind::Deleted => Pigment::Comment,
        _ => Pigment::Plain,
    }
}

/// The colours of one line and the state for the line below it.
pub fn lex(line: &str, language: &str, mut state: LexState) -> (Vec<Span>, LexState) {
    let grammars = limn::lang::all();
    let grammar = grammars.lookup(language_name(language));
    let mut spans: Vec<Span> = Vec::new();
    if line.len() <= LONGEST && grammar.is_some() {
        let base = state.open.len();
        state.open.push_str(line);
        // The state of a line is only given while text follows.
        state.open.push_str("\n\n");
        let mut safe = None;
        limn::scan_from(
            &state.open,
            0,
            &state.checkpoint,
            grammar,
            Some(grammars),
            |token| {
                let (from, to) = token.span();
                let from = from.saturating_sub(base);
                let to = to.saturating_sub(base).min(line.len());
                if from >= to || !line.is_char_boundary(from) || !line.is_char_boundary(to) {
                    return;
                }
                let end = spans.last().map_or(0, |s| s.to);
                if from > end {
                    extend(&mut spans, end, from, Pigment::Plain)
                }
                extend(&mut spans, from.max(end), to, pigment(token.kind))
            },
            |at, checkpoint| {
                safe = Some((at, checkpoint.clone()));
                true
            },
        );
        state.open.pop();
        if let Some((at, checkpoint)) = safe {
            state.checkpoint = checkpoint;
            state.open.drain(..at);
        } else if state.open.len() > OPEN_LIMIT {
            state.open.truncate(base);
        }
    }
    let end = spans.last().map_or(0, |s| s.to);
    if end < line.len() || spans.is_empty() {
        extend(&mut spans, end, line.len(), Pigment::Plain)
    }
    (spans, state)
}
fn extend(spans: &mut Vec<Span>, from: usize, to: usize, colour: Pigment) {
    match spans.last_mut() {
        Some(last) if last.colour == colour => last.to = last.to.max(to),
        _ if from <= to => spans.push(Span { from, to, colour }),
        _ => {}
    }
}

#[cfg(test)]
#[test]
fn a_construct_over_several_lines_keeps_its_colour() {
    let colours = |language: &str, lines: &[&str]| {
        let mut state = LexState::default();
        let mut out = Vec::new();
        for line in lines {
            let (spans, next) = lex(line, language, state);
            assert_eq!(spans.last().map(|s| s.to), Some(line.len()));
            state = next;
            out.push(spans[0].colour)
        }
        out
    };
    use Pigment::*;
    assert_eq!(
        colours("rust", &["/* one", "", "two */", "let a = 1;"]),
        [Comment, Plain, Comment, Keyword]
    );
    assert_eq!(
        colours("python", &["'''one", "two", "'''", "def f(): pass"]),
        [Literal, Literal, Literal, Keyword]
    );
    assert_eq!(
        colours("js", &["`one ${a}", "two`", "const b = 1"]),
        [Literal, Literal, Keyword]
    );
    assert_eq!(
        colours("bash", &["cat <<E", "two", "E", "if true; then"])[1..],
        [Literal, Keyword, Keyword]
    );
    assert_eq!(
        colours("html", &["<!-- one", "two -->"]),
        [Comment, Comment]
    );
    assert_eq!(colours("json", &["{\"a\": \"你好"]), [Plain]);
    assert_eq!(file_language("a/b.tsx"), "tsx");
    assert_eq!(file_language("a/b.unknown"), "");
}
