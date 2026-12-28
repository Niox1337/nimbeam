use super::*;
#[derive(Default)]
pub struct HeldTimeline {
    pub ids: Vec<u64>,
    pub waiting: usize,
    pub pins: usize,
    pub grouped: bool,
}
#[derive(PartialEq, Debug, Clone)]
pub enum Focus {
    Clear,
    Mode(Mode),
    Member(Member),
    Part(u64, usize),
    Thread(u64, bool),
    Composer,
    Account(Member),
    Question(String),
    Menu(&'static str),
    Row(&'static str, usize),
}
impl State {
    pub fn send(&self, msg: Msg) {
        self.messages.borrow_mut().push_back(msg)
    }
    pub fn next(&self) -> Option<Msg> {
        self.messages.borrow_mut().pop_front()
    }
    pub fn waiting(&self) -> bool {
        !self.messages.borrow().is_empty()
    }
    pub fn settle(&mut self) {
        while let Some(msg) = self.next() {
            self.update(msg)
        }
    }
    pub fn focus(&mut self, target: Focus) {
        self.focus = Some(target)
    }
    pub fn look_at(&mut self) {
        if self.inbox.reminder != self.current {
            self.inbox.reminder = None
        }
        if self.front
            && !self.in_settings
            && self.inbox.reminder.is_none()
            && let Some(id) = self.current
            && self.unread.contains_key(&id)
            && let Some(i) = self.at()
        {
            self.note(i, None)
        }
    }
    pub fn usable(&self, a: Agent) -> bool {
        self.installed.contains(&a) || self.finding && self.settings.uses(a)
    }
    pub fn offer(&mut self) {
        self.stage.allow_bypass = self.settings.prefs.allow_bypass;
        self.stage.choices.clone_from(&self.settings.choices);
        self.stage.available.clear();
        for a in ENSEMBLE {
            if self.usable(a) && self.settings.uses(a) {
                self.stage.available.extend(self.settings.members(a))
            }
        }
        if self.current.is_none() && self.composer.has_prompt() {
            return;
        }
        if let Some(account) = self
            .stage
            .account_of(self.setup.conductor, self.setup.account)
        {
            self.setup.account = account
        } else if self.current.is_none() {
            self.lead_with_most_used()
        }
    }
    pub fn lead_with_most_used(&mut self) {
        let mut most = 0;
        for &m in &self.stage.available {
            let n = prompts_to(&self.stage.threads, m);
            if n > most || !self.stage.available.contains(&self.setup.lead()) {
                most = n;
                self.setup.choose(m)
            }
        }
        default_model(self)
    }
    pub fn at(&self) -> Option<usize> {
        self.stage.find(self.current?)
    }
    pub fn ready(&self) -> bool {
        (!self.composer.text().trim().is_empty() || !self.composer.files.is_empty())
            && !self.setup.folder.is_empty()
            && self.stage.available.contains(&self.setup.lead())
    }
}

pub struct State {
    /// Threads whose terminal is shown.
    pub terminals: HashSet<u64>,
    pub services: Vec<crate::terminal::service::ServiceRow>,
    pub service_stops: Vec<u32>,
    pub service_shown: Option<u32>,
    pub stage: Stage,
    pub unsaved: HashSet<u64>,
    pub skipped: UnreadThreads,
    pub settings: Settings,
    pub in_settings: bool,
    pub keys: Keys,
    pub page: SettingsPage,
    pub installed: Vec<Agent>,
    pub find: bool,
    pub save_settings: bool,
    pub sign_in: Option<Member>,
    pub removed: Vec<Member>,
    pub naming: Option<u64>,
    pub name: String,
    pub asking: bool,
    pub finding: bool,
    pub current: Option<u64>,
    pub open_part: Option<usize>,
    pub history: History,
    pub review: Review,
    pub file: FilePanel,
    pub reading: Reading,
    pub activity: Activity,
    pub git: GitState,
    pub guard: Guard,
    pub cue: CueState,
    pub meters: Meters,
    pub pick: Pick,
    pub permissions: ModeMenu,
    pub models: ModelMenu,
    pub composer: Composer,
    pub sending: Sending,
    pub setup: Setup,
    pub choose_folder: bool,
    pub copy: Option<String>,
    pub to_end: bool,
    pub notice: String,
    pub front: bool,
    pub unread: HashMap<u64, News>,
    pub told: Vec<u64>,
    pub inbox: InboxState,
    pub timeline: Timeline,
    pub held: Option<HeldTimeline>,
    pub choosing: bool,
    pub popup: Option<Agent>,
    pub anchor: Option<Rect>,
    pub pictures: PictureState,
    pub design: Design,
    pub dark: bool,
    pub still: bool,
    pub appearance: i32,
    pub now_ms: u64,
    pub messages: std::cell::RefCell<VecDeque<Msg>>,
    pub focus: Option<Focus>,
    pub quit: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            terminals: HashSet::new(),
            services: vec![],
            service_stops: vec![],
            service_shown: None,
            stage: Default::default(),
            unsaved: Default::default(),
            skipped: Default::default(),
            settings: Default::default(),
            in_settings: Default::default(),
            keys: Default::default(),
            page: Default::default(),
            installed: Default::default(),
            find: Default::default(),
            save_settings: Default::default(),
            sign_in: Default::default(),
            removed: Default::default(),
            naming: Default::default(),
            name: Default::default(),
            asking: Default::default(),
            finding: Default::default(),
            current: Default::default(),
            open_part: Default::default(),
            history: Default::default(),
            review: Default::default(),
            file: Default::default(),
            reading: Default::default(),
            activity: Default::default(),
            git: Default::default(),
            guard: Default::default(),
            cue: Default::default(),
            meters: Default::default(),
            pick: Default::default(),
            permissions: Default::default(),
            models: Default::default(),
            composer: Default::default(),
            sending: Default::default(),
            setup: Default::default(),
            choose_folder: Default::default(),
            copy: Default::default(),
            to_end: Default::default(),
            notice: Default::default(),
            front: true,
            unread: Default::default(),
            told: Default::default(),
            inbox: Default::default(),
            timeline: Default::default(),
            held: Default::default(),
            choosing: Default::default(),
            popup: Default::default(),
            anchor: Default::default(),
            pictures: Default::default(),
            design: Default::default(),
            dark: Default::default(),
            still: Default::default(),
            appearance: -1,
            now_ms: Default::default(),
            messages: Default::default(),
            focus: Default::default(),
            quit: false,
        }
    }
}
