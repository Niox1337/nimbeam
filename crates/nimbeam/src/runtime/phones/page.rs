use super::*;
use crate::view::steps::step_words;
use nimbeam_core::without_picture;
use std::borrow::Cow;

impl PhoneWork {
    pub(in crate::runtime) fn rows(&self, s: &State) -> Vec<Row> {
        let mut recent = 0;
        let rows = s.stage.threads.iter().filter_map(|t| {
            let status = status(s, t);
            if status == Status::Idle && !t.pinned && !s.phones.watched.contains(&t.id) {
                if t.inbox.place != Place::Active || recent == RECENT {
                    return None;
                }
                recent += 1
            }
            let asks = s.stage.question(t.id).map(|k| &s.stage.questions[k]);
            let agent = asks.map_or(t.conductor, |q| q.seat.agent);
            Some(Row {
                id: t.id,
                title: t.title.clone(),
                project: project_name(&s.settings, t.home()).into(),
                agent: agent.label().into(),
                logo: logo(agent),
                status,
                activity: activity(s, t).into(),
                note: match asks {
                    Some(q) if q.ask.questions.is_empty() => asked_tool(&q.ask).into(),
                    Some(q) => headline(&q.ask.questions[0].text, 120),
                    None => note(t),
                },
                run: self.run(s, t.id),
                at_ms: self
                    .began
                    .get(&t.id)
                    .map_or_else(|| self.changed.get(&t.id).copied().unwrap_or(t.id), |b| b.1),
                pinned: t.pinned,
                ask: asks.map(|q| Box::new(self.card(s, q))),
            })
        });
        let mut rows: Vec<_> = rows.collect();
        // A new request goes below the ones that wait, everything else has the latest first.
        rows.sort_by_key(|r| match r.status {
            Status::Asks => r.at_ms as i64,
            _ => -(r.at_ms as i64),
        });
        rows
    }

    /// The change of the thread on a phone, or nothing when the thread is gone.
    pub(in crate::runtime) fn page(
        &self,
        s: &mut State,
        dir: &str,
        thread: u64,
        wanted: usize,
        page: &mut Page,
    ) -> Option<Option<Update>> {
        let i = s.stage.find(thread)?;
        if !ensure_entries(s, dir, i) {
            return None;
        }
        if s.unread
            .get(&thread)
            .is_some_and(|news| *news != News::Asks)
        {
            s.note(i, None)
        }
        let t = &s.stage.threads[i];
        let tools = s.stage.tools.get(&thread);
        let tool = |e| tools.and_then(|log| log.details.get(&e));
        let entry = |page: &mut Page, e: usize| -> Vec<Block> {
            let item = &t.entries[e];
            let mut lines = match item.kind {
                EntryKind::Prompt => {
                    let text = prompt(&item.text);
                    let text = match item.from {
                        Some(id) => {
                            format!("{}\n\n{text}", t!("From {name}", name = s.sender(t, id)))
                        }
                        None => text,
                    };
                    vec![Block::line(Kind::Prompt, text)]
                }
                EntryKind::Fault => vec![Block::line(Kind::Fault, tr(&item.text))],
                EntryKind::Step if item.text == nimbeam_core::TIME_LIMIT => {
                    vec![Block::line(Kind::Text, tr(nimbeam_core::TIME_LIMIT))]
                }
                EntryKind::Step
                    if (item.parent.is_some() || item.child)
                        && !tool(e).is_some_and(crate::view::feed::has_detail) =>
                {
                    vec![]
                }
                EntryKind::Step => {
                    let kind = Kind::Step {
                        running: tool(e).is_some_and(|c| !c.done),
                        step: tool(e)
                            .is_some_and(crate::view::feed::has_detail)
                            .then_some(e as u64),
                        failed: item.failed,
                    };
                    let text = if let Some((verb, _)) = item.text.split_once("  ")
                        && !item.about.is_empty()
                        && tool(e).is_some()
                    {
                        format!("{verb}  {}", item.about).into()
                    } else if item.text.contains("  ") {
                        item.text.as_str().into()
                    } else {
                        step_words(&item.text)
                    };
                    vec![Block::line(kind, terminal(&text))]
                }
                EntryKind::Reply => {
                    let reply = item.reply();
                    let stamp = item.rev << 32 ^ reply.len() as u64;
                    let files = Files::default();
                    let text = page.texts.update(e as u64, stamp, reply, &files);
                    let source = markdown::Source::Markdown(reply, &files);
                    blocks(&text.text(source, 1).reply().blocks)
                }
                EntryKind::Score => t.score.iter().map(part).collect(),
            };
            for output in &item.outputs {
                let name = crate::folder_name(&output.path);
                let size = match output.size {
                    0 => t!("Empty").into(),
                    bytes => crate::view::settings_sections::size_label(bytes),
                };
                lines.push(Block::line(Kind::Media, format!("{name} · {size}")));
            }
            lines
        };
        let mut blocks = Vec::new();
        let grown = page
            .sent
            .as_ref()
            .is_some_and(|sent| sent.blocks.len() > wanted * 3);
        if page.sent.is_none() || grown || page.from > t.entries.len() {
            // Goes back from the end until there is enough.
            let mut parts = Vec::new();
            let mut count = 0;
            page.from = t.entries.len();
            while page.from > 0 && count < wanted {
                page.from -= 1;
                let part = entry(page, page.from);
                count += part.len();
                parts.push(part)
            }
            blocks.extend(parts.into_iter().rev().flatten())
        } else {
            for e in page.from..t.entries.len() {
                blocks.extend(entry(page, e))
            }
        }
        let asks = s.stage.question(thread).map(|k| &s.stage.questions[k]);
        let context = t.context(t.lead());
        let shown = Shown {
            blocks,
            more: page.from > 0 && wanted < BLOCKS,
            queue: t
                .queue
                .iter()
                .enumerate()
                .map(|(k, q)| nimbeam_link::Waiting {
                    ticket: q.id,
                    text: q.prompt.text.clone(),
                    files: q
                        .prompt
                        .files
                        .iter()
                        .map(|f| crate::folder_name(f).into())
                        .collect(),
                    now: s.stage.can_steer(thread, q)
                        || k == 0 && !s.stage.busy(thread) && !s.project.preparing(thread),
                })
                .collect(),
            setup: offer::setup(s, t),
            context: context
                .used
                .saturating_mul(100)
                .checked_div(context.size)
                .map(|v| v.min(100) as u8),
            suggestion: s
                .stage
                .suggestion(thread)
                .filter(|_| s.settings.prefs.suggest)
                .unwrap_or_default()
                .into(),
            ask: asks.map(|q| Box::new(self.card(s, q))),
        };
        if page.sent.as_ref() == Some(&shown) {
            return Some(None);
        }
        let old = page.sent.as_ref().map_or(&[][..], |sent| &sent.blocks);
        let same = old.iter().zip(&shown.blocks).take_while(|(a, b)| a == b);
        let keep = same.count();
        let update = Update::Page {
            thread,
            keep,
            blocks: shown.blocks[keep..].to_vec(),
            more: shown.more,
            queue: shown.queue.clone(),
            setup: shown.setup.clone(),
            context: shown.context,
            suggestion: shown.suggestion.clone(),
            ask: shown.ask.clone(),
        };
        page.sent = Some(shown);
        Some(Some(update))
    }

    pub(super) fn card(&self, s: &State, q: &Question) -> Card {
        let ask = &q.ask;
        let choices = choices(q);
        let mut detail = if ask.form || !ask.questions.is_empty() {
            let text = ask.detail.trim();
            let line = (!text.is_empty()).then(|| Block::line(Kind::Text, text));
            line.into_iter().collect()
        } else if ask.changes {
            let thread = s.stage.threads.iter().find(|t| t.id == q.seat.thread);
            let folder = thread.map_or("", |t| match q.seat.part {
                Some(part) => t.part_folder(part),
                None => &t.folder,
            });
            changes(&ask.detail, folder)
        } else {
            code(&ask.detail, "bash")
        };
        if !choices.iter().any(|choice| choice.main) {
            detail.push(Block::line(Kind::Text, COMPUTER))
        }
        let waiting = s.stage.questions.iter();
        let waiting = waiting.filter(|other| other.seat.thread == q.seat.thread);
        let mut card = Card {
            ask: self.ask_id(q),
            seen: String::new(),
            agent: q.seat.agent.label().into(),
            logo: logo(q.seat.agent),
            title: asked_tool(ask).into(),
            detail,
            changed: q.changed_ns.is_some(),
            choices,
            form: ask.questions.iter().map(item).collect(),
        };
        let waiting = waiting.count();
        if waiting > 1 {
            card.title = format!("{} · 1/{waiting}", card.title)
        }
        let shown = serde_json::to_string(&card).unwrap_or_default();
        card.seen = format!("{:x}", self.marks.hash_one(shown));
        card
    }
}

/// Paths and signed lines in the colours of their languages, the paths as seen from the folder.
fn changes(text: &str, folder: &str) -> Vec<Block> {
    let folder = nimbeam_core::own_path(folder);
    let mut lines = blocks(Asked::default().read(text));
    for line in &mut lines {
        line.inset = 0;
        if let (Kind::Text, Some(name)) = (&line.kind, line.cells[0].first_mut()) {
            name.text = within(&name.text, &folder).into()
        }
    }
    lines
}

/// The path as seen from the folder, or all of it for one outside.
fn within<'a>(path: &'a str, folder: &str) -> &'a str {
    let rest = path.strip_prefix(folder).filter(|_| !folder.is_empty());
    let rest = rest.and_then(|rest| rest.strip_prefix(['/', '\\']));
    rest.filter(|rest| !rest.contains("..")).unwrap_or(path)
}

pub(super) fn choices(q: &Question) -> Vec<Choice> {
    let choice = |name: &str, reply, main| Choice {
        name: name.into(),
        reply,
        main,
    };
    if q.ask.form || !q.ask.questions.is_empty() {
        let send = choice(t!("Send"), Reply::Send { items: vec![] }, true);
        let decline = if q.cancels() {
            Some(choice(t!("Cancel"), Reply::Decline, false))
        } else {
            let decline = || choice(t!("Decline"), Reply::Decline, false);
            q.ask.form.then(decline)
        };
        return decline.into_iter().chain([send]).collect();
    }
    if q.ask.permits.is_empty() {
        let allow = (!q.ask.lasting).then(|| choice(t!("Allow"), Reply::Allow, true));
        let deny = choice(t!("Deny"), Reply::Deny, false);
        return [deny].into_iter().chain(allow).collect();
    }
    let refuses = (q.ask.permits.iter()).any(|p| p.kind.starts_with("reject"));
    let deny = (!refuses).then(|| choice(t!("Deny"), Reply::Deny, false));
    let permits = q.ask.permits.iter().enumerate();
    let permits = permits
        .filter(|(_, p)| ONCE.contains(&p.kind.as_str()))
        .map(|(at, p)| choice(&p.name, Reply::Permit { at }, p.kind == "allow_once"));
    deny.into_iter().chain(permits).collect()
}

fn item(from: &nimbeam_core::Enquiry) -> Item {
    Item {
        header: from.header.clone(),
        text: from.text.clone(),
        multiple: from.multiple,
        custom: from.custom,
        lines: from.lines,
        own: from.given.clone(),
        kind: from.kind.clone(),
        optional: !from.required,
        options: from
            .options
            .iter()
            .map(|option| Pick {
                label: option.name().into(),
                description: without_picture(&option.description).into(),
                preview: [
                    option.picture().map_or("", crate::folder_name),
                    &without_picture(&option.preview),
                ]
                .join("\n")
                .trim()
                .into(),
            })
            .collect(),
    }
}

/// The name of the logo of an agent. The last one stands for every added agent.
pub(super) fn logo(agent: nimbeam_core::Agent) -> String {
    let at = agent.index().min(PROFILE_LOGOS.len() - 1);
    PROFILE_LOGOS[at].0.into()
}

fn status(s: &State, t: &Thread) -> Status {
    if s.stage.question(t.id).is_some() || s.asks_in_words(t.id) {
        Status::Asks
    } else if s.stage.busy(t.id) || s.project.preparing(t.id) {
        Status::Working
    } else if s.project.failed(t.id) {
        Status::Failed
    } else {
        match s.unread.get(&t.id) {
            Some(News::Failed) => Status::Failed,
            Some(_) => Status::Unread,
            None => Status::Idle,
        }
    }
}

fn activity(s: &State, t: &Thread) -> &'static str {
    let id = t.id;
    if s.stage.question(id).is_some() {
        ""
    } else if s.project.preparing(id) {
        t!("Setting up the copy")
    } else if s.project.failed(id) {
        t!("Setup did not finish")
    } else if s.stage.parted.contains(&id) {
        t!("Reconnecting")
    } else if s.stage.repeats.contains_key(&id) {
        t!("Repeats itself")
    } else if s
        .stage
        .usage
        .compacting
        .iter()
        .any(|seat| seat.thread == id)
    {
        t!("Compacting context")
    } else if s.stage.busy(id) {
        ""
    } else {
        match s.unread.get(&id) {
            Some(News::Limit) => t!("Stopped at the time limit"),
            Some(News::Ready) => t!("Score ready"),
            _ if t.run.is_some() => t!("The run was interrupted"),
            _ => "",
        }
    }
}

/// The text of a prompt, with the pictures at its end counted instead of named.
fn prompt(text: &str) -> String {
    let mut text = text.trim_end();
    let mut pictures = 0;
    loop {
        let (before, last) = text.rsplit_once('\n').unwrap_or(("", text));
        let folder = std::path::Path::new(last).parent();
        if folder.is_none_or(|f| !f.is_absolute() || !f.ends_with("attachments")) {
            break;
        }
        (text, pictures) = (before.trim_end(), pictures + 1)
    }
    let end = match pictures {
        0 => return text.into(),
        1 => "1 picture".into(),
        n => format!("{n} pictures"),
    };
    format!("{text}\n{end}").trim_start().into()
}

/// What a thread did last.
fn note(t: &Thread) -> String {
    let playing = t.score.iter().find(|p| p.status == PartStatus::Playing);
    if let Some(part) = playing {
        return headline(
            &format!("{}: {}", part.title, step_words(&part.activity)),
            120,
        );
    }
    let last = t.entries.iter().rev().find(|e| !e.text.trim().is_empty());
    let Some(last) = last.filter(|e| e.kind != EntryKind::Prompt) else {
        return String::new();
    };
    let text = match last.kind {
        EntryKind::Step | EntryKind::Score => step_words(&last.text),
        EntryKind::Fault => tr(&last.text).into(),
        _ => last.reply().into(),
    };
    let line = text.lines().rev().find(|line| !line.trim().is_empty());
    let line = line
        .unwrap_or_default()
        .trim_start_matches(['#', '-', '*', '>', ' ', '`']);
    headline(&line.replace("**", ""), 120)
}

fn part(p: &nimbeam_core::Part) -> Block {
    let status = match p.status {
        PartStatus::Playing => Status::Working,
        PartStatus::Done => Status::Unread,
        PartStatus::Failed => Status::Failed,
        PartStatus::Stopped => {
            return Block::line(Kind::Text, format!("{} · {}", p.title, t!("Stopped")));
        }
        PartStatus::Waiting => Status::Idle,
    };
    let mut block = Block::line(Kind::Part(status), &p.title);
    block
        .cells
        .push(vec![Span::plain(terminal(&step_words(&p.activity)))]);
    block
}

fn code(text: &str, language: &str) -> Vec<Block> {
    let mut state = LexState::default();
    let lines = text.trim_end_matches('\n').split('\n').enumerate();
    lines
        .map(|(i, line)| Block {
            kind: Kind::Code { first: i == 0 },
            cells: vec![spans(&code_line(line, language, &mut state, false))],
            ..Block::default()
        })
        .collect()
}

/// The blocks of the window in the words of the connection.
fn blocks(from: &[markdown::Block]) -> Vec<Block> {
    let mut out = Vec::with_capacity(from.len());
    for (i, block) in from.iter().enumerate() {
        let kind = match &block.kind {
            markdown::Kind::Line(_) | markdown::Kind::Paragraph => Kind::Text,
            markdown::Kind::Diff(tone) => Kind::Diff {
                added: *tone == crate::ADDED,
                removed: *tone == REMOVED,
            },
            markdown::Kind::Heading(level) => Kind::Heading(*level),
            markdown::Kind::List | markdown::Kind::Task(_) => Kind::Item,
            markdown::Kind::Rule => Kind::Rule,
            markdown::Kind::Table { head, .. } => Kind::Table { head: *head },
            markdown::Kind::Code { first } => Kind::Code { first: *first == i },
            markdown::Kind::Formula | markdown::Kind::Diagram(_) => {
                for body in &block.cells {
                    let mut text = body.text.as_str();
                    if matches!(block.kind, markdown::Kind::Formula) {
                        text = text
                            .strip_prefix("$$\n")
                            .and_then(|s| s.strip_suffix("\n$$"))
                            .unwrap_or(text);
                    }
                    out.extend(code(text, ""))
                }
                continue;
            }
            markdown::Kind::Media(..) => Kind::Media,
        };
        let mut cells: Vec<_> = block.cells.iter().map(spans).collect();
        if let markdown::Kind::Task(done) = block.kind {
            cells[0] = vec![Span::plain(if done { "☑" } else { "☐" })];
        }
        out.push(Block {
            kind,
            cells,
            quotes: block.quotes,
            inset: (block.inset / 16.).round() as usize,
        })
    }
    out
}

pub(super) fn spans(body: &Inline) -> Vec<Span> {
    let mut out = Vec::new();
    let mut end = 0;
    let plain = |out: &mut Vec<Span>, range: std::ops::Range<usize>| {
        if !range.is_empty() {
            out.push(Span::plain(&body.text[range]))
        }
    };
    for run in &body.runs {
        plain(&mut out, end..run.range.start);
        end = run.range.end;
        let marks = run.marks;
        let look = [
            (marks.strong, 'b'),
            (marks.italic, 'i'),
            (marks.strike, 's'),
            (marks.code || marks.math, 'c'),
        ];
        let web = run.link.starts_with("https://") || run.link.starts_with("http://");
        let tone = COLOR_NAMES[run.style.slot as usize];
        let mut text = &body.text[run.range.clone()];
        if marks.math {
            text = text
                .strip_prefix('$')
                .and_then(|s| s.strip_suffix('$'))
                .unwrap_or(text);
        }
        out.push(Span {
            text: text.into(),
            tone: if run.style == INK { "" } else { tone }.into(),
            look: look.iter().filter(|l| l.0).map(|l| l.1).collect(),
            link: if web {
                run.link.to_string()
            } else {
                String::new()
            },
        })
    }
    plain(&mut out, end..body.text.len());
    out
}

fn terminal(text: &str) -> Cow<'_, str> {
    if !text.contains('\x1b') {
        return text.into();
    }
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                chars.find(|c| matches!(c, '@'..='~'));
            }
            Some(']' | 'P' | '^' | '_') => {
                if chars.find(|c| matches!(c, '\x07' | '\x1b')) == Some('\x1b') {
                    chars.next_if_eq(&'\\');
                }
            }
            Some(' '..='/') => {
                chars.find(|c| matches!(c, '0'..='~'));
            }
            _ => {}
        }
    }
    plain.into()
}

pub(super) fn step(s: &State, thread: u64, step: u64) -> Found {
    let call = s
        .stage
        .tools
        .get(&thread)
        .and_then(|log| log.details.get(&(step as usize)));
    let Some(call) = call.filter(|c| crate::view::feed::has_detail(c)) else {
        return Found::Nothing(t!("Step unavailable.").into());
    };
    let mut out = Vec::new();
    let command = terminal(&call.command);
    if !command.trim().is_empty() {
        out.extend(code(&command, "bash"))
    }
    if let Some(code) = call.bad_code() {
        out.push(Block::line(Kind::Fault, t!("Exit code {code}", code)))
    }
    let output = terminal(&call.output);
    let output = output.trim_end_matches(['\r', '\n']);
    let start = output.ceil_char_boundary(output.len().saturating_sub(64 * 1024));
    let tail = &output[start..];
    let tail = tail
        .rmatch_indices('\n')
        .nth(399)
        .map_or(tail, |(i, _)| &tail[i + 1..]);
    if !tail.trim().is_empty() {
        if tail.len() < output.len() {
            let n = tail.lines().count();
            let text = if n == 1 {
                t!("Last 1 line").into()
            } else {
                t!("Last {n} lines", n)
            };
            out.push(Block::line(Kind::Text, text))
        }
        let lines = tail.lines();
        let lines = lines.map(|line| line.rsplit('\r').find(|s| !s.is_empty()).unwrap_or(""));
        let lines = lines.collect::<Vec<_>>().join("\n");
        let owner = s.stage.find(thread).map(|i| &s.stage.threads[i]);
        let entry = owner.and_then(|t| t.entries.get(step as usize));
        let read = entry.and_then(|e| e.text.strip_prefix("Read  "));
        out.extend(code(&lines, read.map_or("", file_language)))
    }
    if !call.diffs.is_empty() {
        let folder = s
            .stage
            .find(thread)
            .map_or("", |i| s.stage.threads[i].folder.as_str());
        for diff in &call.diffs {
            let lines = nimbeam_core::signed(&diff.before, &diff.after);
            out.extend(changes(
                &terminal(&format!("{}\n{lines}", diff.path)),
                folder,
            ))
        }
    }
    Found::Step(out)
}
