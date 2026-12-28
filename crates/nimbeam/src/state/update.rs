use super::*;
pub enum Msg {
    Picture(PictureAction),
    File(FileMsg),
    Read(Read),
    Activity(ActivityMsg),
    Guard(GuardMsg),
    Cue(CueMsg),
    Keys(KeyMsg),
    Meter(MeterMsg),
    MoveFocus(Focus),
    New,
    Open(u64),
    Timeline(TimelineMsg),
    Inbox(InboxMsg),
    Search(SearchMsg),
    HoldTimeline(bool),
    Terminal,
    Archive(u64),
    Commands(CommandMsg),
    Compose(Writing),
    Prompt(PromptMsg),
    Editor(EditorMsg),
    Send,
    Continue {
        thread: u64,
        member: Member,
    },
    Stop,
    Play,
    Model(ModelMsg),
    Ensemble,
    Accounts(Agent),
    Dismiss,
    Conduct(Member),
    Settings(bool),
    Preference(Preference),
    SignIn(Member),
    Use(Agent, bool),
    AddAccount(Agent),
    RemoveAccount(Member),
    Rename(Option<u64>),
    EditName(String),
    Orchestra(bool),
    Mode(ModeMsg),
    Folder,
    OpenPart(usize),
    ConfirmAlways(Seat, String, bool),
    Answer {
        seat: Seat,
        id: String,
        answer: Answer,
    },
    Changes,
    Git(GitMsg),
    Review(ReviewMsg),
    Inspect(Inspect),
    OpenFile(String),
    Hunk {
        file: usize,
        hunk: usize,
        id: String,
        reject: bool,
    },
    UndoReject,
    Copy(usize),
    PickCopy,
    Front(bool),
    Look,
    ConfigChanged,
    Tick,
}
impl State {
    pub fn update(&mut self, msg: Msg) {
        use Msg::*;
        if matches!(msg, ConfigChanged) {
            self.page.config.check = true;
            return;
        }
        let focusing = matches!(msg, Editor(EditorMsg::Focus(_)));
        if self.file.open()
            && !matches!(msg, File(_) | Tick | Look | Front(_) | MoveFocus(_))
            && !focusing
        {
            return;
        }
        if !focusing && git_intercepts(self, &msg) {
            return;
        }
        if !focusing
            && !matches!(
                msg,
                MoveFocus(_)
                    | Tick
                    | Search(SearchMsg::Select(..))
                    | HoldTimeline(_)
                    | Accounts(_)
                    | Ensemble
                    | Dismiss
            )
        {
            self.notice.clear()
        }
        let switching = matches!(msg, New | Open(_) | Settings(_));
        let reset = switching || matches!(msg, Conduct(_));
        if reset
            || matches!(
                msg,
                Ensemble
                    | Stop
                    | Folder
                    | Mode(_)
                    | Orchestra(_)
                    | Model(ModelMsg::Open)
                    | Meter(MeterMsg::Open(_))
                    | Cue(CueMsg::Open)
                    | Compose(Writing::Attach)
                    | Dismiss
            )
        {
            self.composer.dismiss()
        }
        if reset {
            self.dismiss_settings();
            self.page.archive.clear();
            self.choosing = false;
            self.popup = None;
            self.naming = None;
            self.models.open = false
        }
        if switching || matches!(msg, Dismiss | Ensemble | Accounts(_) | Archive(_)) {
            self.timeline.close()
        }
        if matches!(msg, Dismiss | Changes | Settings(_) | Ensemble) {
            self.reading.menu = false;
            self.reading.pages.open = false
        }
        if matches!(msg, Changes | Settings(_)) {
            self.reading.search = Find::default()
        }
        if self.permissions.open
            && !focusing
            && !matches!(msg, Mode(_) | Tick | Look | Front(_) | HoldTimeline(_))
        {
            self.permissions.open = false;
            if matches!(msg, Dismiss) {
                self.focus(Focus::Composer)
            }
        }
        let close = switching || matches!(msg, Dismiss | Archive(_) | Send | Ensemble);
        let menus = matches!(
            msg,
            Preference(super::Preference::Show(_)) | Timeline(TimelineMsg::Search)
        );
        if self.cue.open
            && (close || menus || matches!(msg, Model(_) | Meter(_) | Read(super::Read::Find)))
        {
            self.cue.open = false;
            if matches!(msg, Dismiss) {
                self.focus(Focus::Composer)
            }
        }
        if self.current.is_none()
            && matches!(msg, Conduct(_) | Orchestra(_) | Model(_) | Git(GitMsg::Own))
        {
            self.composer.drafts.dirty = true
        }
        if close || menus || matches!(msg, Changes | Model(ModelMsg::Open)) {
            self.guard.part = None
        }
        if matches!(msg, Stop | Send | New | Open(_) | Archive(_)) {
            self.guard.play = None
        }
        let before = self.current;
        if close || matches!(msg, Conduct(_)) {
            self.meters.open = None
        }
        match msg {
            Picture(a) => picture_update(self, a),
            File(a) => return update_file(self, a),
            Search(a) => return update_search(self, a),
            Timeline(a) => update_timeline(self, a),
            Inbox(a) => update_inbox(self, a),
            Model(a) => update_model(self, a),
            Activity(a) => update_activity(self, a),
            Read(a) => reading(self, a),
            Guard(a) => guard_update(self, a),
            Cue(a) => cue_update(self, a),
            MoveFocus(target) => self.focus(target),
            Keys(a) => update_keys(self, a),
            Meter(a) => meter_update(self, a),
            New => {
                if self.composer.drafts.unreadable {
                    self.notice = "Drafts could not be read. Changes will not be saved.".into()
                }
                self.review.close();
                self.in_settings = false;
                self.offer();
                self.start_draft();
                self.current = None;
                self.open_part = None;
                self.focus(Focus::Composer)
            }
            Open(id) => {
                self.timeline.question = None;
                self.timeline.restore = self.timeline.places.get(&id).copied();
                self.inbox.reminder = None;
                self.review.close();
                self.in_settings = false;
                self.switch_draft(Some(id));
                self.current = Some(id);
                self.reading.refresh = true;
                self.open_part = None;
                self.to_end = true;
                if let Some(i) = self.at() {
                    self.setup = self.stage.threads[i].setup()
                }
                self.offer();
                self.focus(Focus::Composer)
            }
            HoldTimeline(hold) => self.held = hold.then(|| hold_timeline(self)),
            Archive(id) if !self.stage.busy(id) && self.running_services(Some(id)) > 0 => {
                preference(self, super::Preference::Ask(Confirmation::Archive(id)))
            }
            Archive(id) => archive_thread(self, id),
            Commands(a) => update_commands(self, a),
            Prompt(a) => update_prompt(self, a),
            Compose(a) => compose(self, a),
            Editor(a) => update_editor(self, a),
            Send => send_prompt(self),
            Continue { thread, member } => {
                let label = self.settings.label(member);
                if self.current == Some(thread) && self.stage.continue_with(thread, member, label) {
                    self.setup.choose(member);
                    if let Some(i) = self.at() {
                        self.setup.model.clone_from(&self.stage.threads[i].model);
                        self.setup.effort.clone_from(&self.stage.threads[i].effort)
                    }
                    self.to_end = true
                } else {
                    self.notice = format!("Could not continue with {label}.")
                }
            }
            Stop => self.stage.stops.extend(self.current),
            Play => check_score(self),
            Ensemble => self.choosing = true,
            Accounts(agent) => {
                self.popup = Some(agent);
                self.anchor = None
            }
            Dismiss => {
                if let Some(repository) = self.git.untrusted.take() {
                    self.git
                        .declined
                        .push((repository.root, repository.fingerprint));
                    return;
                }
                if self.models.open {
                    self.focus(Focus::Composer)
                }
                self.models.open = false;
                self.choosing = false;
                self.popup = None;
                self.dismiss_settings();
                self.naming = None
            }
            Conduct(member) => {
                let switched = member.agent != self.setup.conductor;
                self.setup.choose(member);
                if switched {
                    default_model(self)
                }
                self.focus(Focus::Composer)
            }
            Settings(true) => self.show_section(Section::Agents),
            Settings(false) => {
                self.in_settings = false;
                self.focus(Focus::Composer)
            }
            Preference(a) => preference(self, a),
            SignIn(m) => self.sign_in = Some(m),
            Use(a, on) => {
                self.settings.turn(a, on);
                self.save_settings = true;
                self.offer()
            }
            AddAccount(a) => {
                let id = self.settings.add_account(a, self.now_ms);
                if a == Agent::Codex {
                    self.keys.fresh = Some(id)
                }
                self.save_settings = true;
                self.find = true;
                self.offer();
                self.rename(id)
            }
            RemoveAccount(m) => {
                self.naming = None;
                self.settings.accounts.retain(|a| a.id != m.account);
                self.removed.push(m);
                self.save_settings = true;
                self.offer()
            }
            Rename(Some(id)) => self.rename(id),
            Rename(None) => self.naming = None,
            EditName(change) => {
                self.name = change;
                let name = self.name.replace('\n', " ");
                for a in &mut self.settings.accounts {
                    if self.naming == Some(a.id) && !name.trim().is_empty() {
                        a.name = name.trim().into();
                        self.save_settings = true
                    }
                }
            }
            Orchestra(on) => self.setup.orchestra = on,
            Mode(a) => update_mode(self, a),
            Folder => {
                self.choose_folder = true;
                self.composer.drafts.dirty = true
            }
            OpenPart(ix) => self.open_part = (self.open_part != Some(ix)).then_some(ix),
            ConfirmAlways(seat, id, on) => confirm_always(self, seat, &id, on),
            Answer { seat, id, answer } => self.stage.answer(seat, &id, answer),
            Inspect(a) => inspect(self, a),
            Review(a) => update_review(self, a),
            Git(a) => git_update(self, a),
            Terminal => {
                if let Some(id) = self.current
                    && !self.terminals.remove(&id)
                {
                    self.terminals.insert(id);
                }
            }
            Changes => {
                if self.current.is_some() {
                    self.review.toggle()
                }
            }
            OpenFile(path) => self.review.unfold(&path),
            Hunk {
                file,
                hunk,
                id,
                reject,
            } => decide(self, file, hunk, &id, reject),
            UndoReject => {
                if self.can_apply()
                    && let Some(text) = &self.review.undo
                    && let Some(thread) = self.current
                {
                    self.review.pending = Some(Patch {
                        text: text.clone(),
                        reverse: false,
                        thread,
                    })
                }
            }
            Copy(ix) => {
                if let Some(i) = self.at()
                    && let Some(entry) = self.stage.threads[i].entries.get(ix)
                {
                    self.copy = Some(entry.text.clone())
                }
            }
            PickCopy => self.pick.copy = true,
            Front(on) => {
                self.front = on;
                if !on {
                    self.held = None
                }
                if on && self.in_settings && self.page.section == Section::Agents {
                    self.find = true
                }
            }
            Look | Tick | ConfigChanged => {}
        }
        if !self.key_popup() && self.keys.status != KeyStatus::Unknown {
            self.keys.dismiss()
        }
        if self.current != before {
            self.reading = Reading {
                edit: self.reading.edit,
                refresh: self.current.is_some(),
                pending: self.reading.pending,
                ..Default::default()
            };
            self.pick = Pick::default()
        }
        self.look_at()
    }
    fn rename(&mut self, id: u64) {
        if let Some(a) = self.settings.accounts.iter().find(|a| a.id == id) {
            self.naming = Some(id);
            self.name.clone_from(&a.name);
            self.focus(Focus::Account(Member {
                agent: a.agent,
                account: id,
            }))
        }
    }
}

pub fn archive_thread(s: &mut State, id: u64) {
    if !s.stage.archive(id) {
        s.notice = "Wait for the agent to finish before archiving.".into()
    } else if s.current == Some(id) {
        s.defaults();
        s.switch_draft(None);
        s.current = None;
        default_model(s);
        s.review.close()
    }
}
