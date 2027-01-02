use super::*;
pub fn question_key(q: &Question) -> String {
    if !q.ask.form && q.ask.questions.is_empty() {
        "question".into()
    } else {
        format!("ask{}.{:?}.{}", q.seat.thread, q.seat.part, q.ask.id)
    }
}
/// Opens the next other thread that waits for an answer, the ones with a request first.
pub fn next_question(s: &mut State) {
    let waiting = s.waiting_threads();
    let is_open = |id: &u64| s.current == Some(*id);
    let after = s.timeline.question.filter(|id| is_open(id));
    let after = after.and_then(|id| waiting.iter().position(|other| *other == id));
    let from = after.map_or(0, |at| at + 1);
    let mut others = waiting[from..].iter().chain(&waiting[..from]);
    let Some(&id) = others.find(|id| !is_open(id) && s.stage.find(**id).is_some()) else {
        s.timeline.close();
        s.notice = t!("No other questions waiting.").into();
        return;
    };
    let card = s.stage.question(id);
    let card = card.map(|k| question_key(&s.stage.questions[k]));
    s.update(Msg::Open(id));
    s.timeline.restore = None;
    s.timeline.question = Some(id);
    if let Some(card) = card {
        s.focus(Focus::Question(card))
    }
}
