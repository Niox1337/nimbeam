use super::inline::{Files, Inline, Marks, Run, inline_runs, web_addresses};
use super::markdown::{Block, Kind, Reply};
use super::palettes::*;
use crate::lexer::{LexState, Pigment, lex};

pub fn pigment(c: Pigment) -> Tone {
    match c {
        Pigment::Plain => INK,
        Pigment::Keyword => KEYWORD,
        Pigment::Type => TYPE_NAME,
        Pigment::Call => CALL,
        Pigment::Literal => LITERAL,
        Pigment::Number => NUMBER,
        Pigment::Comment => SOFT,
    }
}

pub fn code_line(line: &str, language: &str, state: &mut LexState, output: bool) -> Inline {
    let (spans, next) = lex(line, language, std::mem::take(state));
    *state = next;
    if output && line.contains("://") {
        let body = inline_runs(line, &Files::default(), INK, web_addresses(line));
        if !body.runs.is_empty() {
            return body;
        }
    }
    let runs = spans
        .into_iter()
        .filter(|s| s.to > s.from)
        .map(|s| Run {
            range: s.from..s.to,
            style: pigment(s.colour),
            link: String::new(),
            marks: Marks::default(),
        })
        .collect();
    Inline::new(line.to_owned(), runs)
}

pub fn code_block(id: u64, language: &str, source: &str, output: &str) -> Reply {
    let mut state = LexState::default();
    let mut reply = Reply::new(id);
    let first = if output.is_empty() {
        usize::MAX
    } else {
        source
            .split('\n')
            .count()
            .saturating_sub(output.split('\n').count())
    };
    for (k, line) in source.split('\n').enumerate() {
        let body = code_line(line, language, &mut state, k >= first);
        reply.blocks.push(Block::one(Kind::Code { first: 0 }, body))
    }
    reply
}
