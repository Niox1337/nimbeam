use super::*;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Filter {
    Running,
    Waiting,
    Failed,
}
impl Filter {
    pub fn token(self) -> &'static str {
        match self {
            Self::Running => "is:running",
            Self::Waiting => "is:waiting",
            Self::Failed => "is:failed",
        }
    }
}
fn filter_word(word: &str) -> Option<Filter> {
    [Filter::Running, Filter::Waiting, Filter::Failed]
        .into_iter()
        .find(|f| word.eq_ignore_ascii_case(f.token()))
}
impl Search {
    pub fn toggle_filter(&mut self, f: Filter) {
        let rest = self
            .field
            .split(' ')
            .filter(|w| !w.is_empty() && filter_word(w) != Some(f))
            .collect::<Vec<_>>()
            .join(" ");
        self.field = if self.filters.contains(&f) {
            rest
        } else {
            format!("{} {rest}", f.token())
        }
    }
    pub fn parse_filters(&mut self) {
        if !self.query.contains("is:") {
            return;
        }
        let mut parts = vec![];
        for word in self.query.split(' ') {
            if let Some(f) = filter_word(word) {
                self.filters.push(f)
            } else {
                parts.push(word)
            }
        }
        self.query = parts.join(" ").trim().into()
    }
}
pub fn thread_filter(s: &State, i: usize) -> Option<Filter> {
    let t = s.stage.threads.get(i)?;
    if s.stage.question(t.id).is_some() {
        return Some(Filter::Waiting);
    }
    if s.stage.busy(t.id) {
        return Some(Filter::Running);
    }
    (s.unread.get(&t.id) == Some(&News::Failed)
        || can_retry(&s.stage, i)
        || t.score.iter().any(|p| p.status == PartStatus::Failed))
    .then_some(Filter::Failed)
}
pub fn search_filters(s: &State, filters: &[Filter]) -> (Vec<Filter>, Vec<u64>) {
    let (mut shown, mut rows) = (vec![], vec![]);
    for (i, t) in s.stage.threads.iter().enumerate() {
        if let Some(f) = thread_filter(s, i) {
            if !shown.contains(&f) {
                shown.push(f)
            }
            if filters.contains(&f) {
                rows.push(t.id)
            }
        }
    }
    (shown, rows)
}
