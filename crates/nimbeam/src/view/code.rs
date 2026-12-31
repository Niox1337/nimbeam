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
            link: "".into(),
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

fn outside(path: &str, folder: &str) -> bool {
    let path = path.trim_matches(['"', '\'']);
    if ["~/", "~\\", "$HOME/", "$env:USERPROFILE\\"]
        .iter()
        .any(|p| path.starts_with(p))
    {
        return true;
    }
    let absolute = path.starts_with(['/', '\\']) || path.as_bytes().get(1) == Some(&b':');
    let relative = if absolute {
        if folder.is_empty() {
            return true;
        }
        let Some(rest) = path.strip_prefix(folder.trim_end_matches(['/', '\\'])) else {
            return true;
        };
        if !rest.is_empty() && !rest.starts_with(['/', '\\']) {
            return true;
        }
        rest
    } else {
        path
    };
    let mut depth = 0;
    for part in relative.split(['/', '\\']) {
        match part {
            "" | "." => (),
            ".." if depth == 0 => return true,
            ".." => depth -= 1,
            _ => depth += 1,
        }
    }
    false
}

fn variable(s: &str) -> usize {
    if s.starts_with("${") {
        return s.find('}').map_or(s.len(), |end| end + 1);
    }
    let n = s[1..]
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || b"_:".contains(b))
        .count();
    if n == 0 && s.as_bytes().get(1).is_some_and(|b| b"?#$!@*-".contains(b)) {
        2
    } else {
        1 + n
    }
}

// The ranges cover the original bytes, including spaces and unfinished quotes.
pub fn shell(text: &str, project: Option<&str>) -> Inline {
    let mut out = Inline::default();
    let mut i = 0;
    let mut program = String::new();
    let mut push = false;
    let mut redirect = false;
    let mut pipe: Option<(usize, usize)> = None;
    let mut executable = 0;
    let mut quote = None;
    let mut risk_in_quote = false;
    while i < text.len() {
        let start = i;
        let rest = &text[i..];
        let c = rest.as_bytes()[0];
        let writes = redirect
            || matches!(
                program.as_str(),
                "cp" | "mv"
                    | "tee"
                    | "touch"
                    | "mkdir"
                    | "install"
                    | "out-file"
                    | "set-content"
                    | "add-content"
                    | "new-item"
                    | "copy-item"
                    | "move-item"
                    | "rm"
                    | "remove-item"
            );
        let mut risk = false;
        let mut style = INK;
        if quote.is_some() || matches!(c, b'\'' | b'"') {
            style = LITERAL;
            if quote.is_none() {
                quote = Some(c);
                i += 1;
                risk_in_quote = writes
                    && project.is_some_and(|folder| {
                        outside(
                            &rest[..rest[1..].find(c as char).map_or(rest.len(), |n| n + 2)],
                            folder,
                        )
                    });
                redirect = false;
            }
            risk = risk_in_quote;
            if quote == Some(b'"') && c == b'$' {
                style = TYPE_NAME;
                i += variable(rest);
            } else {
                while let Some(&b) = text.as_bytes().get(i) {
                    if b == b'$' && quote == Some(b'"') {
                        break;
                    }
                    i += 1;
                    if Some(b) == quote {
                        quote = None;
                        break;
                    }
                    if matches!(b, b'\\' | b'\x60') && quote == Some(b'"') && i < text.len() {
                        i += 1
                    }
                }
            }
        } else if c.is_ascii_whitespace() && c != b'\n' {
            i += rest
                .bytes()
                .take_while(|b| b.is_ascii_whitespace() && *b != b'\n')
                .count();
        } else if c == b'#'
            && start
                .checked_sub(1)
                .is_none_or(|n| b" \t\n|&;()".contains(&text.as_bytes()[n]))
        {
            i += rest.find('\n').unwrap_or(rest.len());
            style = SOFT;
        } else if b"|&;()<> \n".contains(&c) {
            i += 1;
            if matches!(c, b'|' | b'&' | b'>' | b'<') && text.as_bytes().get(i) == Some(&c) {
                i += 1
            }
            let op = &text[start..i];
            style = KEYWORD;
            if matches!(c, b'>' | b'<') {
                redirect = c == b'>';
                risk = op == ">" && !text[i..].starts_with('&');
            } else {
                pipe = (op == "|" && program == "curl").then_some((executable, out.runs.len()));
                program.clear();
                push = false;
                redirect = false;
            }
        } else if c == b'$' {
            style = TYPE_NAME;
            i += variable(rest);
            risk = writes
                && matches!(
                    &text[start..i],
                    "$HOME" | "$env:USERPROFILE" | "$env:TEMP" | "$TMPDIR"
                );
            redirect = false;
        } else {
            while let Some(&b) = text.as_bytes().get(i) {
                if b.is_ascii_whitespace() || b"|&;()<>'\"$".contains(&b) {
                    break;
                }
                if matches!(b, b'\\' | b'\x60') && i + 1 < text.len() {
                    i += 1
                }
                i += 1
            }
            let word = &text[start..i];
            let lower = word.to_ascii_lowercase();
            if word.starts_with('-') {
                style = CALL;
                let flags = word
                    .strip_prefix('-')
                    .filter(|f| !f.starts_with('-'))
                    .unwrap_or("");
                risk = match program.as_str() {
                    "remove-item" => matches!(lower.as_str(), "-force" | "-recurse"),
                    "rm" => {
                        flags.contains(['f', 'r', 'R'])
                            || matches!(
                                lower.as_str(),
                                "--force" | "--recursive" | "-force" | "-recurse"
                            )
                    }
                    "git" if push => {
                        flags.contains('f')
                            || lower == "--force"
                            || lower.starts_with("--force-with-lease")
                    }
                    _ => false,
                };
                if matches!(word, "-o" | "--output" | "-OutFile" | "-FilePath") {
                    redirect = true
                }
                if risk && project.is_some() {
                    out.runs[executable].marks.strong = true
                }
            } else if program.is_empty() && !redirect {
                if word.contains('=') && !word.starts_with('/') {
                    style = TYPE_NAME;
                } else {
                    let name = lower
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(&lower)
                        .trim_end_matches(".exe");
                    style = KEYWORD;
                    risk = name == "sudo";
                    if !matches!(name, "sudo" | "env" | "command") {
                        if let Some((from, bar)) = pipe.take()
                            && matches!(
                                name,
                                "bash"
                                    | "zsh"
                                    | "sh"
                                    | "pwsh"
                                    | "powershell"
                                    | "iex"
                                    | "invoke-expression"
                            )
                            && project.is_some()
                        {
                            out.runs[from].marks.strong = true;
                            out.runs[bar].marks.strong = true;
                            risk = true;
                        }
                        executable = out.runs.len();
                        program.push_str(name)
                    }
                }
            } else {
                if program == "git" && word == "push" {
                    push = true
                }
                risk = (writes && project.is_some_and(|folder| outside(word, folder)))
                    || (push && word.starts_with('+'));
                redirect = false;
            }
        }
        out.runs.push(Run {
            range: start..i,
            style,
            link: "".into(),
            marks: Marks {
                strong: risk && project.is_some(),
                ..Marks::default()
            },
        });
    }
    out.text = text.into();
    out
}

pub fn command(ui: &mut cpui::Ui<'_>, look: &crate::Look, body: &Inline, compact: bool) {
    let font = look.font(if compact { 12. } else { 13. }, crate::Face::Mono, false);
    let height = look.line_height(ui.font_system(), font);
    let rich = ui
        .rich_text::<()>(|row| {
            for r in &body.runs {
                let mut colour = look.foreground(r.style);
                if compact {
                    colour = colour.mix(look.color(SOFT), 0.42)
                }
                let span = row.text(&body.text[r.range.clone()]).mono();
                if r.marks.strong {
                    span.text_color(look.color(WAIT)).font_bold().underline();
                } else {
                    span.text_color(colour);
                }
            }
        })
        .w_fill()
        .text_size(font.size)
        .line_height(height);
    if compact {
        rich.truncate();
    } else {
        rich.selectable();
    }
}
