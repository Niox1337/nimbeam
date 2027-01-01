use super::*;

#[derive(Default)]
pub struct Tabs {
    pub ids: Vec<u64>,
    pub(crate) hidden: Vec<u64>,
    pub(crate) changed: bool,
    pub(crate) reveal: bool,
    openers: HashMap<u64, u64>,
    closed: Vec<ClosedTab>,
    pub menu: Option<TabMenu>,
    pub(super) from: Option<u64>,
}

struct ClosedTab {
    id: u64,
    index: usize,
    left: Option<u64>,
    right: Option<u64>,
}

#[derive(Clone, Copy)]
pub struct TabMenu {
    pub thread: Option<u64>,
    pub at: (f32, f32),
}

#[derive(Clone, Copy)]
pub enum CloseTabs {
    One,
    Others,
    Left,
    Right,
    Finished,
    All,
}

pub enum TabMsg {
    Menu(TabMenu),
    Show(u64),
    Move(u64, usize),
    Close(u64, CloseTabs),
    Reopen,
}

impl Tabs {
    pub fn visible(&self) -> bool {
        self.ids.len() >= 2
    }

    pub fn restore(&mut self, ids: &[u64], stage: &Stage) {
        let mut seen = HashSet::new();
        self.ids = ids
            .iter()
            .copied()
            .filter(|&id| seen.insert(id) && stage.find(id).is_some())
            .collect();
        self.changed = self.ids != ids;
    }

    pub(super) fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    fn close(&mut self, id: u64) {
        let Some(index) = self.ids.iter().position(|&tab| tab == id) else {
            return;
        };
        let tab = ClosedTab {
            id,
            index,
            left: self.ids[..index].last().copied(),
            right: self.ids.get(index + 1).copied(),
        };
        self.forget(id);
        self.closed.push(tab)
    }

    pub fn forget(&mut self, id: u64) {
        let before = self.ids.len();
        self.ids.retain(|&tab| tab != id);
        self.changed |= self.ids.len() != before;
        self.closed.retain(|tab| tab.id != id);
        self.openers
            .retain(|&tab, opener| tab != id && *opener != id);
        if self.menu.is_some_and(|m| m.thread == Some(id)) || !self.visible() {
            self.menu = None
        }
        if self.from == Some(id) {
            self.from = None
        }
    }

    pub fn neighbour(&self, current: Option<u64>, forward: bool) -> Option<u64> {
        let n = self.ids.len();
        let at = self.ids.iter().position(|&id| Some(id) == current);
        let index = match (at, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, true) => 0,
            (None, false) => n.saturating_sub(1),
        };
        self.ids.get(index).copied()
    }
}

impl State {
    fn finished(&self, id: u64) -> bool {
        if !can_settle(self, id)
            || self.side_open(id)
            || self.project.preparing(id)
            || self
                .unread
                .get(&id)
                .is_some_and(|&news| news != News::Finished)
            || self.has_thread_edits(id)
        {
            return false;
        }
        if self.current != Some(id) {
            return !self
                .composer
                .drafts
                .saved
                .iter()
                .any(|d| d.thread == Some(id) && !d.is_empty());
        }
        !self.composer.has_prompt()
            && self.sending.revision.is_none()
            && self.history.comments.is_empty()
            && self.review.commits.is_empty()
            && self.review.message.is_empty()
            && self.review.excluded.is_empty()
            && self
                .review
                .writing
                .as_ref()
                .is_none_or(|note| note.field.trim().is_empty())
    }

    pub fn tabs_to_close(&self, id: u64, which: CloseTabs) -> impl Iterator<Item = u64> + '_ {
        let target = self.tabs.ids.iter().position(|&tab| tab == id);
        self.tabs
            .ids
            .iter()
            .enumerate()
            .filter_map(move |(i, &tab)| {
                let at = target?;
                let close = match which {
                    CloseTabs::One => i == at,
                    CloseTabs::Others => i != at,
                    CloseTabs::Left => i < at,
                    CloseTabs::Right => i > at,
                    CloseTabs::Finished => i != at && self.finished(tab),
                    CloseTabs::All => true,
                };
                close.then_some(tab)
            })
    }

    pub(super) fn close_plan(&self, id: u64, which: CloseTabs) -> (Vec<u64>, Option<u64>) {
        let closing: Vec<_> = self.tabs_to_close(id, which).collect();
        let next = self
            .current
            .filter(|tab| closing.contains(tab))
            .and_then(|current| {
                let ids = &self.tabs.ids;
                let i = ids.iter().position(|&tab| tab == current)?;
                let closed: HashSet<_> = closing.iter().copied().collect();
                self.tabs
                    .openers
                    .get(&current)
                    .into_iter()
                    .chain(&ids[i + 1..])
                    .chain(ids[..i].iter().rev())
                    .copied()
                    .find(|tab| !closed.contains(tab))
            });
        (closing, next)
    }

    fn show_in_sidebar(&mut self, id: u64) {
        let Some(i) = self.stage.find(id) else { return };
        self.held = None;
        self.timeline.hidden = false;
        let t = &self.stage.threads[i];
        match t.inbox.place {
            Place::Snoozed(_) => self.inbox.snoozed = true,
            Place::Settled(_) => self.inbox.settled = true,
            Place::Active => {
                let prefs = &mut self.settings.prefs;
                let before = prefs.folded.len();
                prefs.folded.retain(|path| path != t.home());
                self.save_settings |= before != prefs.folded.len();
                if t.origin.is_some() && !prefs.folded_threads.is_empty() {
                    let (rows, _) = thread_order(self);
                    let mut child = i;
                    while let Some(parent) =
                        rows.iter().find(|r| r.i == child).and_then(|r| r.parent)
                    {
                        self.save_settings |= self
                            .settings
                            .prefs
                            .folded_threads
                            .remove(&self.stage.threads[parent].id);
                        child = parent;
                    }
                }
            }
        }
        self.timeline.reveal = Some(id);
        self.focus(Focus::Thread(id, false))
    }

    pub(crate) fn tab_ids(&self) -> &[u64] {
        if self.settings.prefs.thread_tabs {
            &self.tabs.ids
        } else {
            &self.tabs.hidden
        }
    }

    pub fn reset_tabs(&mut self) {
        let old = std::mem::take(&mut self.tabs);
        if self.settings.prefs.thread_tabs {
            self.tabs.restore(&old.hidden, &self.stage);
            if let Some(id) = self.current {
                self.select_thread(id)
            }
        } else {
            self.tabs.hidden = old.ids;
            if self.timeline.in_tab {
                self.timeline.close()
            }
        }
        self.tabs.changed |= old.changed;
    }

    pub(super) fn select_thread(&mut self, id: u64) {
        if !self.settings.prefs.thread_tabs {
            self.current = Some(id);
            return;
        }
        let opener = self.current.or(self.tabs.from.take());
        if !self.tabs.ids.contains(&id) {
            if let Some(from) = opener.filter(|from| self.tabs.ids.contains(from)) {
                self.tabs.openers.insert(id, from);
            }
            self.tabs.closed.retain(|tab| tab.id != id);
            self.tabs.ids.push(id);
            self.tabs.changed = true
        }
        self.tabs.reveal = true;
        self.current = Some(id)
    }

    pub(super) fn update_tabs(&mut self, msg: TabMsg) {
        if !self.settings.prefs.thread_tabs {
            return;
        }
        self.tabs.menu = None;
        match msg {
            TabMsg::Menu(menu) => {
                self.timeline.close();
                self.tabs.menu = Some(menu);
                self.focus(Focus::Menu("tabs"))
            }
            TabMsg::Show(id) => self.show_in_sidebar(id),
            TabMsg::Reopen => {
                let Some(tab) = self
                    .tabs
                    .closed
                    .pop()
                    .filter(|tab| self.stage.find(tab.id).is_some())
                else {
                    return;
                };
                let ids = &self.tabs.ids;
                let position = |id| ids.iter().position(|&other| other == id);
                let at = tab
                    .left
                    .and_then(position)
                    .map(|i| i + 1)
                    .or_else(|| tab.right.and_then(position))
                    .unwrap_or(tab.index.min(ids.len()));
                self.update(Msg::Open(tab.id));
                self.update_tabs(TabMsg::Move(tab.id, at))
            }
            TabMsg::Move(id, before) => {
                let ids = &mut self.tabs.ids;
                if let Some(i) = ids.iter().position(|&tab| tab == id) {
                    ids.remove(i);
                    let at = (before - usize::from(before > i)).min(ids.len());
                    ids.insert(at, id);
                    self.tabs.changed |= at != i;
                }
            }
            TabMsg::Close(id, which) => {
                let (closing, next) = self.close_plan(id, which);
                if closing.is_empty() {
                    return;
                }
                for tab in closing {
                    self.tabs.close(tab)
                }
                if let Some(next) = next {
                    self.update(Msg::Open(next))
                } else if self.tabs.ids.is_empty() {
                    self.update(Msg::New)
                }
            }
        }
    }
}

#[test]
fn closing_returns_to_the_opener_then_right_then_left_and_forgets_gone_threads() {
    let mut s = test_helper::sample();
    for id in 8..=10 {
        s.stage.restore(Thread::new(id, "Thread", s.setup.clone()));
    }
    s.tabs.restore(&[7, 88, 8, 7], &s.stage);
    assert_eq!(s.tabs.ids, [7, 8]);
    for id in [9, 10, 9] {
        s.update(Msg::Open(id));
    }
    let close = |id| Msg::Tab(TabMsg::Close(id, CloseTabs::One));
    s.composer.show("draft");
    s.update(close(9));
    assert_eq!(s.current, Some(7));
    s.update(command(&s, "reopen_tab").unwrap());
    assert_eq!(s.composer.text(), "draft");
    assert_eq!(s.tabs.ids, [7, 8, 9, 10]);
    s.update(Msg::Archive(7));
    assert_eq!(s.tabs.ids, [8, 9, 10]);
    s.update(close(9));
    assert_eq!(s.current, Some(10));
    s.update(close(10));
    assert_eq!(s.current, Some(8));
    assert!(window_keys(&s, cpui::Shortcut::command('w')).is_none());
    s.update(command(&s, "close_tab").unwrap());
    assert_eq!(s.current, None);

    for id in 11..=14 {
        s.stage.restore(Thread::new(id, "Thread", s.setup.clone()));
    }
    for id in [8, 11, 12, 13, 9, 14, 10] {
        s.update(Msg::Open(id));
    }
    s.stage.live.push(test_helper::seat(11));
    s.stage.questions.push(Question {
        seat: test_helper::seat(12),
        ..Default::default()
    });
    s.unread.insert(13, News::Unread);
    s.unread.insert(14, News::Finished);
    for state in [SideState::Waiting, SideState::Running] {
        s.sides.insert(
            14,
            vec![SideNote {
                state,
                ..Default::default()
            }],
        );
        assert!(!s.tabs_to_close(8, CloseTabs::Finished).any(|id| id == 14));
    }
    s.sides.remove(&14);
    s.update(Msg::Tab(TabMsg::Close(8, CloseTabs::Finished)));
    assert_eq!(s.unread.get(&14), Some(&News::Finished));
    assert_eq!(s.tabs.ids, [8, 11, 12, 13, 9]);
    assert_eq!(s.current, Some(9));
    assert_eq!(s.composer.text(), "draft");

    s.update(Msg::Preference(Preference::ThreadTabs));
    assert_eq!(s.current, Some(9));
    assert!(command(&s, "close_tab").is_none());
    s.update(Msg::Open(11));
    assert!(s.tabs.ids.is_empty());
    s.update(Msg::Preference(Preference::ThreadTabs));
    assert_eq!(s.tabs.ids, [8, 11, 12, 13, 9]);
    s.update(Msg::Open(9));
    assert_eq!(s.composer.text(), "draft");

    s.update(close(11));
    s.update(Msg::Archive(8));
    s.update(command(&s, "reopen_tab").unwrap());
    assert_eq!(s.tabs.ids, [11, 12, 13, 9]);
}
