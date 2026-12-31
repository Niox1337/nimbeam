use crate::{
    host::Host,
    session::{Parted, Session},
    view::{self, Look},
};
use cpui::{App, Key, Ui};
use nimbeam_link::{Identity, Invitation, Known, Offer, Phone, Query, Target, from_hex, to_hex};
use nimbeam_locale::t;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The unsent text of each computer by thread, with 0 for the next new one.
type Drafts = BTreeMap<String, BTreeMap<u64, String>>;

/// What the phone keeps about its computer.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Kept {
    /// The keys of the phone.
    key: String,
    /// The public key of the computer.
    pub computer: String,
    pub name: String,
    addresses: Vec<String>,
}

/// What a page wants to happen.
pub enum Ask {
    Pair(String),
    Accept,
    Cancel,
    Forget(String),
    Switch(String),
    Add,
    Photos,
    Link(String),
}

pub struct Remote {
    file: PathBuf,
    drafts: Drafts,
    /// When the drafts were written.
    written: Duration,
    pub host: Box<dyn Host>,
    pub kept: Vec<Kept>,
    paused: std::collections::HashMap<String, Session>,
    pub adding: bool,
    picking: Option<(String, Option<u64>)>,
    pub phone: Option<Phone>,
    pub session: Session,
    pub look: Look,
    /// The text in the field for the link.
    pub link: String,
    pub problem: String,
    /// An invitation that has opened the app and waits for the user.
    pub offer: Option<Invitation>,
    /// The keys of a pairing that has not succeeded yet.
    pairing: Option<Kept>,
    #[cfg(not(target_os = "ios"))]
    front: bool,
    deep: bool,
    started: bool,
    /// The name of the language in use, and of the one whose texts were asked for.
    language: String,
    asked: String,
    /// Whether the themes in use stand still, and their colours.
    #[cfg(not(target_os = "ios"))]
    dressed: (bool, nimbeam_link::Colors),
    #[cfg(test)]
    pub now: std::time::Duration,
}

impl Remote {
    pub fn new(dir: PathBuf, host: impl Host + 'static) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self {
            file: dir.join("computer.json"),
            drafts: Default::default(),
            written: Duration::ZERO,
            kept: vec![],
            paused: Default::default(),
            adding: false,
            picking: None,
            host: Box::new(host),
            phone: None,
            session: Session::default(),
            look: Look::default(),
            link: String::new(),
            problem: String::new(),
            offer: None,
            pairing: None,
            #[cfg(not(target_os = "ios"))]
            front: false,
            deep: false,
            started: false,
            language: String::new(),
            asked: String::new(),
            #[cfg(not(target_os = "ios"))]
            dressed: Default::default(),
            #[cfg(test)]
            now: std::time::Duration::ZERO,
        }
    }

    pub fn paired(&self) -> bool {
        !self.kept.is_empty()
    }

    pub fn pairing(&self) -> bool {
        self.pairing.is_some()
    }

    fn inside(&self) -> bool {
        self.offer.is_some()
            || self.pairing()
            || self.adding
            || self.session.new
            || self.session.open.is_some()
    }

    fn save(&self, file: &Path, data: Vec<u8>) -> io::Result<()> {
        #[cfg(target_os = "ios")]
        return crate::host::apple::save(file, &data);
        #[cfg(not(target_os = "ios"))]
        {
            let new = file.with_extension("new");
            fs::write(&new, data)?;
            fs::rename(new, file)
        }
    }

    fn connect(&mut self, ui: &Ui<'_>, key: &str, target: Target) -> bool {
        self.phone = None;
        if cfg!(test) {
            return true;
        }
        let own = Known {
            name: self.host.name(),
            kind: self.host.kind().into(),
        };
        let waker = ui.waker();
        let notify = Arc::new(move || waker.wake());
        let identity = Identity::parse(key);
        self.phone = identity.and_then(|key| Phone::start(key, target, own, notify).ok());
        self.phone.is_some()
    }

    /// Connects to the computer that the phone knows.
    fn resume(&mut self, ui: &Ui<'_>) {
        self.session = Session::default();
        let Some(kept) = self.kept.first() else {
            self.phone = None;
            return;
        };
        self.session = self.paused.remove(&kept.computer).unwrap_or_default();
        self.session.computer.clone_from(&kept.name);
        let computer = from_hex(&kept.computer).and_then(|key| key.try_into().ok());
        let key = kept.key.clone();
        let addresses = kept.addresses.clone();
        let target = computer.map(|computer| Target {
            computer,
            addresses,
            secret: None,
        });
        if !target.is_some_and(|target| self.connect(ui, &key, target)) {
            self.problem = t!("The connection could not be started.").into()
        }
    }

    fn pair(&mut self, ui: &Ui<'_>, invitation: Invitation) {
        let Ok(identity) = Identity::new() else {
            self.problem = t!("The connection could not be started.").into();
            return;
        };
        let key = identity.text();
        self.problem.clear();
        self.pause();
        self.pairing = Some(Kept {
            key: key.clone(),
            computer: to_hex(&invitation.computer),
            name: String::new(),
            addresses: invitation.addresses.clone(),
        });
        if !self.connect(ui, &key, invitation.into()) {
            self.pairing = None;
            self.problem = t!("The connection could not be started.").into();
            self.resume(ui)
        }
    }

    fn pause(&mut self) {
        self.phone = None;
        let mut s = std::mem::take(&mut self.session);
        // During a pairing the session of the computer is already put away.
        if self.pairing.take().is_none()
            && let Some(k) = self.kept.first()
        {
            s.hear(nimbeam_link::ClientEvent::Lost, std::time::Duration::ZERO);
            s.rows.clear();
            s.open = None;
            s.listed = false;
            s.line = crate::session::Line::Joining;
            s.note = None;
            s.lost = None;
            self.paused.insert(k.computer.clone(), s);
        }
    }

    fn remember(&mut self) {
        let data = serde_json::to_vec(&self.kept).unwrap_or_default();
        if self.save(&self.file, data).is_err() {
            self.problem = t!("Could not save the computers").into()
        }
    }

    /// Writes the drafts that have changed, at most once a second or when the app leaves.
    fn write_drafts(&mut self, ui: &mut Ui<'_>, leaves: bool) {
        let mut drafts = Drafts::new();
        let open = self.kept.first().map(|k| (&k.computer, &self.session));
        for (computer, session) in self.paused.iter().chain(open) {
            for (thread, draft) in &session.drafts {
                if !draft.text.trim().is_empty() {
                    let texts = drafts.entry(computer.clone()).or_default();
                    texts.insert(thread.unwrap_or_default(), draft.text.clone());
                }
            }
        }
        if drafts == self.drafts {
            return;
        }
        let next = self.written + Duration::from_secs(1);
        if !leaves && ui.elapsed() < next {
            return ui.request_repaint_after(next - ui.elapsed());
        }
        let data = serde_json::to_vec(&drafts).unwrap_or_default();
        let _ = self.save(&self.file.with_file_name("drafts.json"), data);
        self.written = ui.elapsed();
        self.drafts = drafts
    }

    fn read_drafts(&mut self) {
        let text = fs::read(self.file.with_file_name("drafts.json")).unwrap_or_default();
        self.drafts = serde_json::from_slice(&text).unwrap_or_default();
        for (computer, texts) in &self.drafts {
            if self.kept.iter().any(|k| k.computer == *computer) {
                let session = self.paused.entry(computer.clone()).or_default();
                for (thread, text) in texts {
                    let draft = session.drafts.entry((*thread != 0).then_some(*thread));
                    draft.or_default().text.clone_from(text)
                }
            }
        }
    }

    fn forget(&mut self, ui: &Ui<'_>, id: &str) {
        let active = self.kept.first().is_some_and(|k| k.computer == id);
        self.kept.retain(|k| k.computer != id);
        self.paused.remove(id);
        self.remember();
        if active {
            self.resume(ui)
        }
    }

    /// Takes in what has come from the computer.
    fn listen(&mut self, ui: &Ui<'_>) {
        while let Some(event) = self.phone.as_ref().and_then(Phone::event) {
            self.session.hear(event, ui.elapsed())
        }
        if let Some(parted) = self.session.parted.take() {
            if self.pairing.take().is_some() {
                self.problem =
                    t!("This code is no longer valid. Make a new one on the computer.").into();
                return self.resume(ui);
            }
            if parted == Parted::Removed {
                if let Some(k) = self.kept.first() {
                    self.forget(ui, &k.computer.clone())
                }
                self.problem = t!("This phone was removed on the computer.").into()
            }
        }
        if let Some(new) = self.session.addresses.take() {
            let paired = self.pairing.is_some();
            if let Some(kept) = self.pairing.take() {
                self.kept.retain(|c| c.computer != kept.computer);
                if let Some(old) = self.paused.remove(&kept.computer) {
                    self.session.drafts = old.drafts
                }
                self.kept.insert(0, kept);
                self.adding = false;
                self.link.clear()
            }
            if let Some(kept) = self.kept.first_mut()
                && (paired
                    || !new.is_empty() && kept.addresses != new
                    || kept.name != self.session.computer)
            {
                if !new.is_empty() {
                    kept.addresses = new;
                }
                kept.name.clone_from(&self.session.computer);
                self.remember()
            }
        }
    }

    fn speak(&mut self, name: String, texts: &BTreeMap<String, String>) {
        let id = name.split(' ').next().unwrap_or_default();
        nimbeam_locale::set(id, texts.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        self.language = name
    }

    /// Takes over the language of the computer.
    fn follow_language(&mut self, ui: &Ui<'_>) {
        if self.session.offer == Offer::default() {
            return;
        }
        if let Some(texts) = self.session.texts.take() {
            let name = self.asked.clone();
            let data = serde_json::to_vec(&(&name, &texts)).unwrap_or_default();
            let _ = self.save(&self.file.with_file_name("language.json"), data);
            self.speak(name, &texts);
            ui.waker().wake()
        }
        let wanted = &self.session.offer.language;
        if !self.session.up() || *wanted == self.language {
            self.asked.clear()
        } else if wanted.is_empty() {
            self.asked.clear();
            self.session.texts = Some(BTreeMap::new());
            ui.waker().wake()
        } else if self.asked != *wanted {
            self.asked.clone_from(wanted);
            self.session.query(Query::Texts)
        }
    }

    /// Takes over the colours of the computer.
    fn follow_colors(&mut self, ui: &Ui<'_>) {
        let offer = &self.session.offer;
        if !self.session.up() || *offer == Offer::default() || offer.colors == self.look.colors {
            return;
        }
        self.look.colors.clone_from(&offer.colors);
        let data = serde_json::to_vec(&self.look.colors).unwrap_or_default();
        let _ = self.save(&self.file.with_file_name("colors.json"), data);
        ui.waker().wake()
    }

    pub fn ask(&mut self, ui: &Ui<'_>, ask: Ask) {
        match ask {
            Ask::Pair(link) => match Invitation::parse(&link) {
                Some(invitation) => self.pair(ui, invitation),
                None => self.problem = t!("This is not a link from Nimbeam.").into(),
            },
            Ask::Accept => {
                if let Some(invitation) = self.offer.take() {
                    self.pair(ui, invitation)
                }
            }
            Ask::Cancel => {
                self.offer = None;
                self.adding = false;
                self.link.clear();
                self.problem.clear();
                if self.pairing.take().is_some() {
                    self.resume(ui)
                }
            }
            Ask::Forget(id) => self.forget(ui, &id),
            Ask::Add => self.adding = true,
            Ask::Switch(id) => {
                if let Some(i) = self.kept.iter().position(|k| k.computer == id)
                    && i != 0
                {
                    self.pause();
                    let next = self.kept.remove(i);
                    self.kept.insert(0, next);
                    self.remember();
                    self.resume(ui)
                }
            }
            Ask::Photos => {
                let thread = self.session.thread();
                let count = self.session.drafts.entry(thread).or_default().photos.len();
                if count < 4
                    && self.picking.is_none()
                    && let Some(k) = self.kept.first()
                    && self.host.pick(4 - count, ui.waker())
                {
                    self.picking = Some((k.computer.clone(), thread))
                }
            }
            Ask::Link(address) => self.host.open(&address),
        }
    }
}

impl App for Remote {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.started {
            self.started = true;
            // Protected files are read on the first frame, after prewarming.
            self.kept = fs::read(&self.file)
                .ok()
                .and_then(|text| {
                    serde_json::from_slice(&text)
                        .or_else(|_| serde_json::from_slice(&text).map(|k| vec![k]))
                        .ok()
                })
                .unwrap_or_default();
            self.read_drafts();
            let kept = fs::read(self.file.with_file_name("language.json"));
            if let Ok((name, texts)) = serde_json::from_slice(&kept.unwrap_or_default()) {
                self.speak(name, &texts)
            } else if nimbeam_locale::system_language(&cpui::preferred_languages()) == "zh-Hans" {
                self.speak("zh-Hans".into(), &nimbeam_locale::chinese_for_phones())
            }
            let kept = fs::read(self.file.with_file_name("colors.json"));
            self.look.colors =
                serde_json::from_slice(&kept.unwrap_or_default()).unwrap_or_default();
            self.resume(ui)
        }
        #[cfg(test)]
        {
            self.now = ui.elapsed()
        }
        #[cfg(target_os = "ios")]
        let (activated, swipe, height, keyboard) = {
            let display = crate::host::apple::display(ui, &self.look.colors);
            (
                display.resumed,
                display.swipe,
                display.height,
                display.keyboard,
            )
        };
        #[cfg(not(target_os = "ios"))]
        let (activated, swipe, height, keyboard) = {
            let front = ui.window_focused();
            let activated = front && !self.front;
            self.front = front;
            let (width, window) = ui.window_size();
            let (top, height) = ui.local("page", || (0., window));
            // The page is shorter than its window while the keyboard is up.
            let full = ui.local_mut(
                "full",
                || (width, window, 0.),
                |full| {
                    let same = (full.0, full.1) == (width, window);
                    let old = if same { full.2 } else { 0. };
                    let height = if height < window { height } else { 0. };
                    *full = (width, window, height.max(old));
                    full.2
                },
            );
            let up = height < full;
            let keyboard = if up { window - top - height } else { 0. };
            (activated, false, height, keyboard)
        };
        if activated && let Some(phone) = &self.phone {
            phone.wake();
            self.session.lost = self.session.lost.map(|_| ui.elapsed())
        }
        if let Some(link) = self.host.link() {
            self.offer = Invitation::parse(&link);
            if self.offer.is_some() {
                self.problem.clear();
                self.session.close();
                ui.close_dialog("sheet");
            } else {
                self.problem = t!("This is not a link from Nimbeam.").into()
            }
        }
        self.listen(ui);
        self.follow_language(ui);
        self.follow_colors(ui);
        if self.paired() && !self.adding && self.offer.is_none() && !self.problem.is_empty() {
            self.session
                .tell(std::mem::take(&mut self.problem), false, ui.elapsed());
        }
        if let Some((computer, thread)) = &self.picking
            && let Some(photos) = self.host.photos()
        {
            if self.kept.first().is_some_and(|k| k.computer == *computer) && !self.pairing() {
                let draft = self.session.drafts.entry(*thread).or_default();
                for (bytes, png) in photos.into_iter().take(4 - draft.photos.len()) {
                    if let Ok(preview) = cpui::Bitmap::from_png(&png)
                        && !bytes.is_empty()
                    {
                        let file = String::new();
                        draft.photos.push(crate::session::Photo {
                            file,
                            bytes,
                            preview: Some(preview),
                        });
                    } else {
                        self.problem = t!("Could not read the photo").into()
                    }
                }
            }
            self.picking = None
        }
        if self.session.panel.is_some() {
            if swipe || ui.take_key(Key::Escape) {
                self.session.close();
                ui.close_dialog("sheet")
            }
        } else if self.inside() && (swipe || ui.take_key(Key::Escape)) {
            if self.offer.is_some() || self.pairing() || self.adding {
                self.ask(ui, Ask::Cancel)
            } else if self.session.new {
                self.session.new = false
            } else {
                self.session.show(None)
            }
        }
        #[cfg(not(target_os = "ios"))]
        {
            let (still, colors) = (self.host.reduced(), &self.look.colors);
            if still != self.dressed.0 || *colors != self.dressed.1 {
                let [light, dark] = [false, true].map(|dark| {
                    let mut theme = view::theme(dark, colors);
                    if still {
                        theme.motion = 0.
                    }
                    theme
                });
                ui.set_themes(light, dark);
                ui.set_appearance(match colors.always_dark {
                    None => cpui::Appearance::System,
                    Some(false) => cpui::Appearance::Light,
                    Some(true) => cpui::Appearance::Dark,
                });
                self.dressed = (still, colors.clone())
            }
        }
        self.look.keyboard = keyboard;
        self.look.shorter = height < self.look.height;
        self.look.height = height;
        let (ask, view) = ui.column().w_fill().h_fill().children_with_response(|ui| {
            ui.column()
                .absolute()
                .inset(0)
                .bottom(if cfg!(target_os = "ios") {
                    keyboard
                } else {
                    0.
                })
                .children(|ui| view::show(ui, self))
        });
        #[cfg(not(target_os = "ios"))]
        if view.rect().h > 0. && view.rect().h != height {
            let page = (view.rect().y, view.rect().h);
            ui.local_mut("page", || page, |p| *p = page);
            ui.request_repaint()
        }
        #[cfg(target_os = "ios")]
        let _ = view;
        if let Some(ask) = ask {
            self.ask(ui, ask)
        }
        let deep = self.inside() || self.session.panel.is_some();
        if deep != self.deep {
            self.deep = deep;
            self.host.deep(deep)
        }
        let leaves = !cfg!(target_os = "ios") && !ui.window_focused();
        self.write_drafts(ui, leaves);
        if let Some(phone) = &self.phone {
            for request in self.session.out.drain(..) {
                phone.send(request)
            }
        }
    }
}
