use super::*;
pub fn question_key(q: &Question) -> String {
    if !q.ask.form && q.ask.questions.is_empty() {
        "question".into()
    } else {
        format!("ask{}.{:?}.{}", q.seat.thread, q.seat.part, q.ask.id)
    }
}
pub fn next_question(s: &mut State) {
    let mut seen = HashSet::new();
    let mut first = None;
    let mut after = s.timeline.question.is_none() || s.timeline.question != s.current;
    for q in &s.stage.questions {
        let id = q.seat.thread;
        if !seen.insert(id) {
            continue;
        }
        if s.current == Some(id) {
            after = true;
            continue;
        }
        if s.stage.find(id).is_none() {
            continue;
        }
        if first.is_none() || after {
            first = Some(q)
        }
        if after {
            break;
        }
    }
    let Some(q) = first else {
        s.timeline.close();
        s.notice = t!("No other questions waiting.").into();
        return;
    };
    let id = q.seat.thread;
    let card = question_key(q);
    s.update(Msg::Open(id));
    s.timeline.restore = None;
    s.timeline.question = Some(id);
    s.focus(Focus::Question(card))
}
