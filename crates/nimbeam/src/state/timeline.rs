use super::*;
pub fn news_for(s: &State, id: u64) -> Option<News> {
    if s.stage.question(id).is_some() {
        return Some(News::Asks);
    }
    s.unread
        .get(&id)
        .map(|&n| if n == News::Asks { News::Unread } else { n })
}
pub fn thread_order(s: &State) -> (Vec<usize>, usize, usize, bool) {
    let threads = &s.stage.threads;
    let mut rows = vec![];
    let active = threads
        .iter()
        .enumerate()
        .filter(|(_, t)| t.inbox.place == Place::Active);
    if let Some(held) = &s.held {
        let mut positions: HashMap<_, _> = active.map(|(i, t)| (t.id, i)).collect();
        let (mut waiting, mut pins) = (0, 0);
        for (k, id) in held.ids.iter().enumerate() {
            if let Some(i) = positions.remove(id) {
                rows.push(i);
                if k < held.waiting {
                    waiting += 1
                } else if k < held.waiting + held.pins {
                    pins += 1
                }
            }
        }
        for (i, t) in threads.iter().enumerate().rev() {
            if positions.is_empty() {
                break;
            }
            if positions.remove(&t.id).is_some() {
                rows.push(i)
            }
        }
        return (rows, waiting, pins, held.grouped);
    }
    let (mut unread, mut pinned, mut folders) = (vec![], vec![], vec![]);
    let mut groups = HashMap::new();
    let mut first = None;
    let mut grouped = false;
    for (i, t) in active {
        let home = t.home();
        grouped |= *first.get_or_insert(home) != home;
        match news_for(s, t.id) {
            Some(News::Asks) => rows.push(i),
            Some(_) => unread.push(i),
            None if t.pinned => pinned.push(i),
            None => {
                let group = *groups.entry(home).or_insert_with(|| {
                    folders.push(Vec::<usize>::new());
                    folders.len() - 1
                });
                folders[group].push(i)
            }
        }
    }
    rows.extend(unread);
    let waiting = rows.len();
    let pins = pinned.len();
    rows.extend(pinned);
    rows.extend(folders.into_iter().flatten());
    (rows, waiting, pins, grouped)
}
pub fn hold_timeline(s: &State) -> HeldTimeline {
    let (rows, waiting, pins, grouped) = thread_order(s);
    HeldTimeline {
        ids: rows.into_iter().map(|i| s.stage.threads[i].id).collect(),
        waiting,
        pins,
        grouped,
    }
}
pub fn timeline(s: &State) -> (Vec<usize>, usize) {
    let (mut rows, waiting, pins, grouped) = thread_order(s);
    if grouped && !s.settings.prefs.folded.is_empty() {
        let mut k = 0;
        rows.retain(|&i| {
            k += 1;
            k <= waiting + pins
                || !s
                    .settings
                    .prefs
                    .folded
                    .iter()
                    .any(|p| p == s.stage.threads[i].home())
        })
    }
    if s.inbox.snoozed {
        rows.extend(away_rows(s, true))
    }
    if s.inbox.settled {
        rows.extend(away_rows(s, false))
    }
    (rows, waiting)
}
pub fn away_rows(s: &State, snoozed: bool) -> Vec<usize> {
    let mut rows: Vec<_> = s
        .stage
        .threads
        .iter()
        .enumerate()
        .filter_map(|(i, t)| match t.inbox.place {
            Place::Snoozed(at) if snoozed => Some((i, at)),
            Place::Settled(at) if !snoozed => Some((i, at)),
            _ => None,
        })
        .collect();
    if snoozed && s.inbox.snoozed {
        rows.sort_by_key(|&(_, t)| t)
    }
    if !snoozed && s.inbox.settled {
        rows.sort_by_key(|&(_, t)| std::cmp::Reverse(t))
    }
    rows.into_iter().map(|(i, _)| i).collect()
}
#[derive(Default)]
pub struct Timeline {
    pub offset: f32,
    pub height: f32,
    pub reveal: Option<u64>,
    pub hidden: bool,
    pub focus: Option<u64>,
    pub menu: Option<u64>,
    pub times: bool,
    pub editing: bool,
    pub confirm: bool,
    pub renaming: Option<u64>,
    pub field: String,
    pub search: Search,
    pub question: Option<u64>,
    pub places: HashMap<u64, Passage>,
    pub restore: Option<Passage>,
    pub exporting: Option<u64>,
    pub deleting: Option<u64>,
}
pub enum TimelineMsg {
    Hide,
    Focus(u64),
    Fold(String),
    Start(String),
    More(u64),
    Pin,
    Rename,
    Edit(String),
    Save,
    Export,
    Delete,
    Confirm,
    Search,
    Question,
    Prompts,
    Number(usize),
    Next(bool),
}
impl Timeline {
    pub fn close(&mut self) {
        self.reveal = None;
        self.menu = None;
        self.times = false;
        self.confirm = false;
        self.renaming = None;
        if self.search.open {
            self.search = Search::default()
        }
    }
}
pub fn update_timeline(s: &mut State, action: TimelineMsg) {
    let t = &mut s.timeline;
    match action {
        TimelineMsg::Question => next_question(s),
        TimelineMsg::Prompts | TimelineMsg::Search => {
            let prompts = matches!(action, TimelineMsg::Prompts);
            if prompts && s.current.is_none() {
                return;
            }
            t.close();
            if prompts {
                t.search.prompts = s.current
            } else {
                s.composer.dismiss()
            }
            begin_search(s);
            s.focus(Focus::Menu("query"))
        }
        TimelineMsg::Focus(id) => t.reveal = Some(id),
        TimelineMsg::Hide => {
            t.close();
            s.held = None;
            t.hidden = !t.hidden
        }
        TimelineMsg::Fold(path) => {
            t.close();
            let f = &mut s.settings.prefs.folded;
            if f.contains(&path) {
                f.retain(|p| p != &path)
            } else {
                f.push(path)
            }
            s.save_settings = true
        }
        TimelineMsg::Start(path) => {
            s.page.launch = Some(path);
            s.update(Msg::New)
        }
        TimelineMsg::More(id) => {
            t.close();
            t.menu = Some(id);
            s.focus(Focus::Menu("pin"))
        }
        TimelineMsg::Pin => {
            let Some(id) = t.menu else { return };
            t.close();
            let Some(i) = s.stage.find(id) else { return };
            let item = &mut s.stage.threads[i];
            item.pinned = !item.pinned;
            if !item.pinned {
                s.inbox.offer(Undo {
                    id,
                    action: PutAway::Unpinned,
                    before: Inbox::default(),
                })
            } else if s.inbox.undo.is_some_and(|u| u.action == PutAway::Unpinned) {
                s.inbox.forget(id)
            }
            s.stage.saves.push(id)
        }
        TimelineMsg::Rename => {
            let Some(id) = t.menu else { return };
            t.close();
            let Some(i) = s.stage.find(id) else { return };
            t.renaming = Some(id);
            t.field.clone_from(&s.stage.threads[i].title);
            s.focus(Focus::Thread(id, true))
        }
        TimelineMsg::Edit(change) => t.field = change,
        TimelineMsg::Save => {
            let Some(id) = t.renaming.take() else { return };
            let title = t.field.trim();
            if !title.is_empty()
                && let Some(i) = s.stage.find(id)
            {
                s.stage.threads[i].title = title.into();
                s.stage.saves.push(id)
            }
            t.reveal = Some(id);
            s.focus(Focus::Thread(id, false))
        }
        TimelineMsg::Export => {
            t.exporting = t.menu;
            t.close()
        }
        TimelineMsg::Delete => {
            let Some(id) = t.menu else { return };
            if s.stage.busy(id) {
                return;
            }
            if s.settings.prefs.confirm_delete {
                t.confirm = true;
                s.focus(Focus::Menu("cancel"))
            } else {
                t.deleting = Some(id);
                t.close()
            }
        }
        TimelineMsg::Confirm => {
            if t.confirm {
                t.deleting = t.menu;
                t.close()
            }
        }
        TimelineMsg::Number(n) => {
            if let Some(&i) = timeline(s).0.get(n) {
                s.send(Msg::Open(s.stage.threads[i].id))
            }
        }
        TimelineMsg::Next(forward) => {
            let rows = timeline(s).0;
            if rows.is_empty() {
                return;
            }
            let at = rows
                .iter()
                .position(|&i| Some(s.stage.threads[i].id) == s.current)
                .map_or(if forward { 0 } else { rows.len() - 1 }, |k| {
                    cycle(k, rows.len(), forward)
                });
            s.send(Msg::Open(s.stage.threads[rows[at]].id))
        }
    }
}
