use super::*;
#[derive(Clone, Copy, PartialEq)]
pub enum Snooze {
    Hour,
    Evening,
    Tomorrow,
    Week,
}
pub enum InboxMsg {
    Settled,
    Snoozed,
    Settle(u64),
    Reopen(u64),
    Times,
    Snooze(Snooze),
    Wake(u64),
    Unread(u64),
    /// The question in the last reply needs no answer.
    Answered(u64),
    Undo,
}
#[derive(Clone, Copy, PartialEq)]
pub enum PutAway {
    Settled,
    Snoozed,
    Archived,
    Unpinned,
}
#[derive(Clone, Copy)]
pub struct Undo {
    pub id: u64,
    pub action: PutAway,
    pub before: Inbox,
}
#[derive(Default)]
pub struct InboxState {
    pub settled: bool,
    pub snoozed: bool,
    pub pending: Option<(u64, Snooze)>,
    pub labels: HashMap<u64, String>,
    pub due_ns: u64,
    pub reminder: Option<u64>,
    pub undo: Option<Undo>,
    pub undo_ns: u64,
    pub requested: bool,
    pub archived: Option<Thread>,
}
impl InboxState {
    pub fn offer(&mut self, item: Undo) {
        self.undo = Some(item);
        self.undo_ns = 0;
        self.requested = false;
        self.archived = None
    }
    pub fn forget(&mut self, id: u64) {
        if self.undo.is_some_and(|u| u.id == id) {
            self.undo = None;
            self.undo_ns = 0;
            self.requested = false;
            self.archived = None
        }
    }
}
impl State {
    pub fn note(&mut self, i: usize, news: Option<News>) {
        let Some(t) = self.stage.threads.get_mut(i) else {
            return;
        };
        let id = t.id;
        if let Some(mark) = news
            && !matches!(t.inbox.place, Place::Snoozed(_))
        {
            self.unread.insert(id, mark);
        } else {
            self.unread.remove(&id);
        }
        if t.inbox.unread == news {
            return;
        }
        t.inbox.unread = news;
        if !self.stage.saves.contains(&id) {
            self.stage.saves.push(id)
        }
    }
    pub fn remind(&mut self, i: usize, news: News) {
        let Some(t) = self.stage.threads.get(i) else {
            return;
        };
        if self.current == Some(t.id) {
            self.inbox.reminder = Some(t.id)
        }
        self.note(i, Some(news))
    }
    pub fn place(&mut self, i: usize, place: Place) {
        let Some(t) = self.stage.threads.get_mut(i) else {
            return;
        };
        let id = t.id;
        t.inbox.place = place;
        if !self.stage.saves.contains(&id) {
            self.stage.saves.push(id)
        }
        if self
            .inbox
            .undo
            .is_some_and(|u| matches!(u.action, PutAway::Settled | PutAway::Snoozed))
        {
            self.inbox.forget(id)
        }
    }
    pub fn put_away(&mut self, i: usize, place: Place) {
        let Some(t) = self.stage.threads.get(i) else {
            return;
        };
        let id = t.id;
        let before = t.inbox;
        if matches!(place, Place::Settled(_)) {
            self.stage.threads[i].inbox.asks = false
        }
        self.place(i, place);
        self.note(i, None);
        self.inbox.offer(Undo {
            id,
            before,
            action: if matches!(place, Place::Settled(_)) {
                PutAway::Settled
            } else {
                PutAway::Snoozed
            },
        })
    }
    pub fn wake(&mut self, i: usize) {
        let Some(t) = self.stage.threads.get(i) else {
            return;
        };
        let news = t.inbox.unread.unwrap_or(News::Unread);
        self.place(i, Place::Active);
        self.remind(i, news)
    }
}
pub fn restore_mark(unread: &mut HashMap<u64, News>, t: &Thread) {
    if let Some(mark) = t.inbox.unread
        && !matches!(t.inbox.place, Place::Snoozed(_))
    {
        unread.insert(
            t.id,
            if mark == News::Asks {
                News::Unread
            } else {
                mark
            },
        );
    }
}
pub fn can_settle(s: &State, id: u64) -> bool {
    !s.stage.busy(id) && s.stage.question(id).is_none() && s.git.thread != Some(id)
}
pub fn update_inbox(s: &mut State, action: InboxMsg) {
    let menu = s.timeline.menu;
    if !matches!(action, InboxMsg::Times) {
        s.timeline.close()
    }
    match action {
        InboxMsg::Settled => s.inbox.settled = !s.inbox.settled,
        InboxMsg::Snoozed => s.inbox.snoozed = !s.inbox.snoozed,
        InboxMsg::Settle(id) => {
            if let Some(i) = s.stage.find(id)
                && can_settle(s, id)
                && s.stage.threads[i].inbox.place == Place::Active
            {
                s.put_away(i, Place::Settled(s.now_ms))
            }
        }
        InboxMsg::Reopen(id) => {
            if let Some(i) = s.stage.find(id)
                && matches!(s.stage.threads[i].inbox.place, Place::Settled(_))
            {
                s.place(i, Place::Active)
            }
        }
        InboxMsg::Times => {
            let Some(id) = menu.or(s.current) else { return };
            if s.stage.question(id).is_some() {
                return;
            }
            if menu.is_none() {
                let Some(i) = s.stage.find(id) else { return };
                if matches!(s.stage.threads[i].inbox.place, Place::Snoozed(_)) {
                    return;
                }
                s.timeline.menu = Some(id)
            }
            s.timeline.times = true;
            s.focus(Focus::Menu("hour"))
        }
        InboxMsg::Snooze(choice) => {
            if let Some(id) = menu {
                s.inbox.pending = Some((id, choice))
            }
        }
        InboxMsg::Wake(id) => {
            if let Some(i) = s.stage.find(id)
                && matches!(s.stage.threads[i].inbox.place, Place::Snoozed(_))
            {
                s.wake(i)
            }
        }
        InboxMsg::Unread(id) => {
            if let Some(i) = s.stage.find(id) {
                s.remind(i, News::Unread)
            }
        }
        InboxMsg::Answered(id) => {
            if let Some(i) = s.stage.find(id) {
                s.stage.threads[i].inbox.asks = false;
                s.stage.saves.push(id);
                if s.unread.get(&id) == Some(&News::Asks) {
                    s.note(i, None)
                }
            }
        }
        InboxMsg::Undo => s.inbox.requested = true,
    }
}
pub fn receive_news(s: &mut State, i: usize, news: News) -> bool {
    let Some(t) = s.stage.threads.get(i) else {
        return false;
    };
    let visible = s.front && !s.in_settings && s.current == Some(t.id);
    let place = t.inbox.place;
    if matches!(place, Place::Snoozed(_))
        && matches!(news, News::Finished | News::Ready | News::Limit)
    {
        s.note(i, Some(news));
        return false;
    }
    let woke = place != Place::Active && matches!(news, News::Failed | News::Asks);
    if woke {
        s.place(i, Place::Active)
    }
    if news == News::Unread || woke {
        s.remind(i, news)
    } else if !visible && news != News::Repeats {
        s.note(i, Some(news))
    }
    !visible && news != News::Unread
}
