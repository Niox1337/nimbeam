//! Lets paired phones follow the threads, answer requests, stop runs and send prompts.

mod actions;
mod changes;
mod files;
mod folders;
pub(super) mod offer;
mod page;
pub(super) mod projects;
mod search;
mod usage;
use super::{Notify, Worker};
pub(super) use actions::Call;
pub(in crate::runtime) use actions::Submission;
pub(in crate::runtime) use offer::{folders, workflows};
use page::{logo, spans};

use crate::{
    COLOR_NAMES, INK, LexState, PairedPhone, REMOVED, State, asked_tool, ensure_entries,
    file_language, project_name,
    view::{
        code::code_line,
        inline::{Files, Inline},
        markdown::{self, MarkdownCache},
        question::Asked,
    },
};
use nimbeam_core::{
    Answer, EntryKind, FormAction, News, PartStatus, Place, Prompt, Question, Thread, headline,
    proxy_changes, proxy_for,
};
use nimbeam_link::{
    Action, Block, Card, Choice, Event, Found, Identity, Invitation, Item, Kind, Link, Named,
    Offer, Outcome, PORT, Pick, Query, RELAY, Relay, Reply, Request, Row, Server, Sheet, Span,
    Status, Update, VERSION, from_hex, to_hex,
};
use nimbeam_locale::{mark, t, tr};
use nimbeam_style::{PHONE_ICON, logos::PROFILE_LOGOS, phone_page};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    hash::{BuildHasher, RandomState},
    mem::take,
    sync::{Arc, LazyLock, mpsc::TryRecvError},
    time::Duration,
};

fn refused(text: &str) -> Outcome {
    Outcome::Refused(tr(text).into())
}

fn finished<T: Send + 'static>(worker: &Worker<T>) -> Option<Result<T, TryRecvError>> {
    match worker.result() {
        Err(TryRecvError::Empty) => None,
        done => Some(done),
    }
}
const MESSAGE: usize = 10 * 1024;
const HOST: &str = mark!("Connect to the host on the computer.");
const TRUST: &str = mark!("Check repository trust on the computer.");

static PAGE: LazyLock<String> = LazyLock::new(|| phone_page(false));
/// The shortest time between two updates of a phone.
const PACE_NS: u64 = 200_000_000;
const INVITED: Duration = Duration::from_secs(600);
/// The idle threads that a phone sees.
const RECENT: usize = 30;
/// The most blocks a phone may ask for.
const BLOCKS: usize = 5000;
/// The outcomes that are kept to be asked for again.
const RESULTS: usize = 256;
/// How often it tries to listen before it gives up.
const TRIES: u32 = 15;
/// The answers of an agent that a phone may give.
const ONCE: [&str; 2] = ["allow_once", "reject_once"];
const COMPUTER: &str = mark!("Answer this on the computer.");

/// What the computer keeps about its phones.
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    /// The keys of the computer.
    key: String,
    port: u16,
    #[serde(default)]
    phones: Vec<PairedPhone>,
}

/// A connected phone and what it has been told.
struct Guest {
    link: Link,
    key: String,
    rows: Option<Vec<Row>>,
    /// The thread it shows, and how many blocks it wants of it.
    watch: Option<(u64, usize)>,
    page: Option<Page>,
    due_ns: u64,
    offer: Arc<Offer>,
    sheet: Option<Sheet>,
    review: Option<changes::Review>,
    meters: Option<Vec<nimbeam_link::Meter>>,
    projects: Option<Vec<nimbeam_link::ProjectInfo>>,
    search: Option<search::Search>,
    queries: Vec<(String, Worker<Found>)>,
}

#[derive(Default)]
pub(super) struct Page {
    /// The first entry that is shown.
    from: usize,
    texts: MarkdownCache,
    sent: Option<Shown>,
}

#[derive(PartialEq)]
struct Shown {
    blocks: Vec<Block>,
    more: bool,
    queue: Vec<nimbeam_link::Waiting>,
    setup: nimbeam_link::Setup,
    context: Option<u8>,
    suggestion: String,
    ask: Option<Box<Card>>,
}

#[derive(Default)]
pub struct PhoneWork {
    kept: Option<Kept>,
    server: Option<Server>,
    relay: Option<Relay>,
    /// The state of the proxy with which the relay was reached.
    proxy: u64,
    invited_ns: u64,
    /// When it tries again to listen, and how often it has tried.
    again_ns: u64,
    tries: u32,
    /// Whether phones could connect when it last ran.
    on: bool,
    guests: Vec<Guest>,
    catalogue: offer::Catalogue,
    pending: Vec<actions::Pending>,
    /// Where the shell of the user looks for programs.
    pub login: Option<String>,
    uploads: HashMap<String, files::Uploads>,
    changed: HashMap<u64, u64>,
    /// The actions of the phones that were carried out last.
    results: VecDeque<(String, String, Outcome)>,
    /// Differs each time the application runs.
    boot: String,
    marks: RandomState,
    /// When the run of each busy thread began, by both clocks.
    began: HashMap<u64, (u64, u64)>,
}

impl PhoneWork {
    /// Returns when it wants to run again.
    pub fn tick(&mut self, s: &mut State, dir: &str, now: u64, notify: &Notify) -> Option<u64> {
        if self.kept.is_none() && self.boot.is_empty() {
            self.boot = nimbeam_link::random::<8>().map_or(String::new(), |r| to_hex(&r));
            self.kept = read(&file(s)).ok().flatten();
            if let Some(kept) = &self.kept {
                s.phones.list.clone_from(&kept.phones)
            }
        }
        for key in take(&mut s.phones.removed) {
            self.remove(s, &key)
        }
        self.complete(s, dir);
        self.serve(s, now, notify);
        self.uploads
            .retain(|_, u| u.expiry.is_none_or(|at| at > now));
        let mut more = None;
        for _ in 0..32 {
            let Some(event) = self.server.as_ref().and_then(Server::event) else {
                more = None;
                break;
            };
            self.event(s, dir, event, now, notify);
            more = Some(now + 1);
        }
        s.phones.watched = self
            .guests
            .iter()
            .filter_map(|g| Some(g.watch?.0))
            .collect();
        let mut expiry = None;
        for (phone, u) in &mut self.uploads {
            if s.phones.online.contains(phone) {
                u.expiry = None
            } else {
                let at = *u.expiry.get_or_insert(now + 600_000_000_000);
                expiry = Some(expiry.map_or(at, |v: u64| v.min(at)))
            }
        }
        let due = [self.invited_ns, self.again_ns]
            .into_iter()
            .chain(expiry)
            .chain(more);
        due.filter(|at| *at > now)
            .chain(self.report(s, dir, now, notify))
            .min()
    }

    /// Listens while the setting is on or the popup is open, and lets a new phone in during the
    /// latter.
    fn serve(&mut self, s: &mut State, now: u64, notify: &Notify) {
        let on = s.settings.prefs.phones || s.phones.adding;
        if on && !self.on {
            s.phones.problem.clear();
            (self.tries, self.again_ns) = (0, 0)
        }
        self.on = on;
        if !on {
            (self.server, self.relay) = (None, None);
            self.guests.clear();
            s.phones.online.clear();
            self.again_ns = 0;
            if self.invited_ns > 0 {
                self.invited_ns = 0;
                s.phones.link.clear()
            }
        } else if self.server.is_none() && s.phones.problem.is_empty() && now >= self.again_ns {
            match self.listen(s, notify) {
                Ok(server) => (self.server, self.tries) = (Some(server), 0),
                Err(_) if self.tries < TRIES => {
                    self.tries += 1;
                    self.again_ns = now + 1_000_000_000
                }
                Err(problem) => s.phones.problem = problem,
            }
        }
        let Some(server) = &self.server else {
            s.phones.adding &= s.phones.problem.is_empty();
            return;
        };
        let relay = relay(&s.settings.prefs);
        if self.relay.as_ref().map(|r| r.address.as_str()) != relay {
            // The phones learn whether there is a relay when they connect again.
            self.guests.clear();
            self.relay = None
        }
        let proxy = proxy_changes();
        if self.proxy != proxy {
            self.proxy = proxy;
            self.relay = None
        }
        if self.relay.is_none()
            && let Some(relay) = relay
            && let Some(kept) = &self.kept
            && let Some(identity) = Identity::parse(&kept.key)
        {
            let proxies = Arc::new(proxy_for);
            self.relay =
                Relay::start(identity, relay.into(), server.port, proxies, notify.clone()).ok()
        }
        let relayed = self.relay.as_ref().is_some_and(Relay::is_up);
        let open = || addresses(server.port, relay.filter(|_| relayed), None);
        if relayed != s.phones.relayed {
            s.phones.relayed = relayed;
            // The code leads to the page of the relay while there is one.
            if let Some(mut invitation) = Invitation::parse(&s.phones.link) {
                invitation.addresses = open();
                s.phones.link = invitation.link()
            }
        }
        if !s.phones.adding {
            if self.invited_ns > 0 {
                server.withdraw_invitation();
                self.invited_ns = 0;
                s.phones.link.clear()
            }
        } else if self.invited_ns == 0 || now >= self.invited_ns {
            match server.invite(open(), INVITED) {
                Ok(invitation) => {
                    s.phones.link = Invitation::link(&invitation);
                    self.invited_ns = now + INVITED.as_nanos() as u64
                }
                Err(_) => {
                    s.phones.adding = false;
                    s.phones.problem = t!("Could not make a code.").into()
                }
            }
        }
    }

    /// Returns what to tell the user when it fails.
    fn listen(&mut self, s: &mut State, notify: &Notify) -> Result<Server, String> {
        const UNREADABLE: &str = mark!("phones.json could not be read.");
        if self.kept.is_none() {
            let kept = match read(&file(s)).map_err(|_| tr(UNREADABLE))? {
                Some(kept) => kept,
                None => Kept {
                    key: Identity::new()
                        .map_err(|_| t!("Could not make a code."))?
                        .text(),
                    port: PORT,
                    phones: vec![],
                },
            };
            s.phones.list.clone_from(&kept.phones);
            self.kept = Some(kept)
        }
        let kept = self.kept.as_mut().ok_or(tr(UNREADABLE))?;
        let identity = Identity::parse(&kept.key).ok_or(tr(UNREADABLE))?;
        let phones = kept
            .phones
            .iter()
            .filter_map(|p| from_hex(&p.key)?.try_into().ok());
        let server = Server::start(
            identity,
            phones,
            kept.port,
            (PAGE.as_bytes(), PHONE_ICON),
            notify.clone(),
        )
        .map_err(|_| t!("Another program uses port {port}.", port = kept.port))?;
        // The port only changes while no phone knows it.
        if kept.phones.is_empty() {
            kept.port = server.port;
            self.keep(s)
                .map_err(|_| t!("The list of phones could not be saved."))?
        }
        Ok(server)
    }

    fn keep(&self, s: &State) -> std::io::Result<()> {
        let Some(kept) = &self.kept else {
            return Ok(());
        };
        nimbeam_core::write_whole(&file(s), &serde_json::to_string(kept)?)
    }

    fn remove(&mut self, s: &mut State, key: &str) {
        if let Some(kept) = &mut self.kept {
            kept.phones.retain(|p| p.key != key)
        }
        let bytes = from_hex(key).and_then(|bytes| bytes.try_into().ok());
        if let (Some(server), Some(bytes)) = (&self.server, bytes) {
            server.forget(&bytes)
        }
        for guest in self.guests.extract_if(.., |g| g.key == key) {
            guest.link.dismiss(&Update::Removed)
        }
        s.phones.online.remove(key);
        s.phones.folders.retain(|(phone, _)| phone != key);
        self.uploads.remove(key);
        self.revoke(key);
        self.results.retain(|r| r.0 != key);
        if self.keep(s).is_err() {
            s.notice = t!("The list of phones could not be saved.").into()
        }
    }

    fn event(&mut self, s: &mut State, dir: &str, event: Event, now: u64, notify: &Notify) {
        match event {
            Event::Joined {
                link,
                paired,
                name,
                kind,
                version,
            } => {
                let key = to_hex(&link.key);
                let Some(kept) = &mut self.kept else { return };
                if paired {
                    kept.phones.retain(|p| p.key != key);
                    kept.phones.push(PairedPhone {
                        key: key.clone(),
                        added_ms: s.now_ms,
                        ..PairedPhone::default()
                    });
                    s.phones.adding = false;
                    if !s.settings.prefs.phones {
                        s.settings.prefs.phones = true;
                        s.save_settings = true
                    }
                }
                let Some(phone) = kept.phones.iter_mut().find(|p| p.key == key) else {
                    return link.dismiss(&Update::Removed);
                };
                (phone.name, phone.kind, phone.seen_ms) = (name, kind, s.now_ms);
                s.phones.list.clone_from(&kept.phones);
                if self.keep(s).is_err() && paired {
                    s.notice = t!("The list of phones could not be saved.").into()
                }
                let port = self.server.as_ref().map_or(PORT, |server| server.port);
                link.send(&Update::Welcome {
                    version: VERSION,
                    computer: computer_name(),
                    projects: true,
                    addresses: addresses(port, None, relay(&s.settings.prefs)),
                });
                if version != VERSION {
                    return link.dismiss(&Update::Pong);
                }
                self.catalogue.refresh(s, now, notify);
                link.send(&Update::Offer((*self.catalogue.offer).clone()));
                s.phones.online.insert(key.clone());
                self.uploads.remove(&key);
                self.guests.push(Guest {
                    link,
                    key,
                    rows: None,
                    watch: None,
                    page: None,
                    due_ns: 0,
                    offer: self.catalogue.offer.clone(),
                    sheet: None,
                    review: None,
                    meters: None,
                    projects: None,
                    search: None,
                    queries: vec![],
                })
            }
            Event::Heard { link, request } => {
                if let Some(at) = self.guests.iter().position(|g| g.link.id == link) {
                    self.request(s, dir, at, request, notify)
                }
            }
            Event::Left { link } => {
                for guest in self.guests.extract_if(.., |g| g.link.id == link) {
                    s.phones.online.remove(&guest.key);
                    let kept = self.kept.iter_mut().flat_map(|k| &mut k.phones);
                    for phone in kept
                        .chain(&mut s.phones.list)
                        .filter(|p| p.key == guest.key)
                    {
                        phone.seen_ms = s.now_ms
                    }
                }
                s.phones.online = self.guests.iter().map(|g| g.key.clone()).collect()
            }
        }
    }

    fn request(&mut self, s: &mut State, dir: &str, at: usize, request: Request, notify: &Notify) {
        let guest = &mut self.guests[at];
        match request {
            Request::Hello { .. } => {}
            Request::Ping => guest.link.send(&Update::Pong),
            Request::Watch { thread, rows } => {
                let wanted = thread.map(|t| (t, rows.clamp(1, BLOCKS)));
                if guest.watch != wanted {
                    let before = std::mem::replace(&mut guest.watch, wanted);
                    guest.page = None;
                    // A thread is read when it is opened and until it is left.
                    for (id, _) in before.into_iter().chain(wanted) {
                        if let Some(i) = s.stage.find(id) {
                            s.note(i, None)
                        }
                    }
                }
            }
            Request::Show { sheet } => {
                if sheet == guest.sheet {
                    return;
                }
                guest.review =
                    matches!(sheet, Some(Sheet::Changes(_))).then(changes::Review::default);
                guest.meters = None;
                guest.projects = None;
                if sheet == Some(Sheet::Usage) {
                    usage::refresh(s)
                }
                guest.sheet = sheet;
            }
            Request::Upload { file, data, last } => {
                let uploads = self.uploads.entry(guest.key.clone()).or_default();
                uploads.add(file, &data, last);
                // A client takes a silent connection for a dead one.
                guest.link.send(&Update::Pong)
            }
            Request::Query { id, query } => {
                let missing = || Found::Nothing(t!("Query unavailable.").into());
                if id.is_empty() || id.len() > MESSAGE {
                    guest.link.send(&Update::Found {
                        id,
                        found: missing(),
                    });
                    return;
                }
                let found = match query {
                    Query::Threads(text) => {
                        let phone = guest.key.clone();
                        for g in &mut self.guests {
                            if g.key == phone {
                                g.search = None
                            }
                        }
                        if text.len() <= MESSAGE {
                            self.guests[at].search = Some(search::Search::new(s, id, &text));
                            return;
                        }
                        missing()
                    }
                    Query::Step { thread, step } => page::step(s, thread, step),
                    Query::File { thread, seen, path } => {
                        let snap = guest.review.as_ref().and_then(|r| r.seen(thread, &seen));
                        if guest.queries.len() < 32
                            && let Some(snap) = snap
                            && let Ok(worker) = Worker::start(notify, move || snap.file(&path))
                        {
                            guest.queries.push((id, worker));
                            return;
                        }
                        Found::Nothing(t!("The file has changed.").into())
                    }
                    Query::Texts => Found::Texts(nimbeam_locale::phone_texts()),
                    Query::Folders(_) if !s.settings.prefs.phones_choose => {
                        Found::Nothing(tr(actions::OFF).into())
                    }
                    Query::Folders(folder) => {
                        if guest.queries.len() < 32
                            && let Ok(worker) =
                                Worker::start(notify, move || folders::list(&folder))
                        {
                            guest.queries.push((id, worker));
                            return;
                        }
                        missing()
                    }
                };
                self.guests[at].link.send(&Update::Found { id, found })
            }
            Request::Act { .. } | Request::Check { .. } => {
                let (id, action) = match request {
                    Request::Act { id, action } => (id, Some(action)),
                    Request::Check { id } => (id, None),
                    _ => unreachable!(),
                };
                let phone = guest.key.clone();
                if matches!(action, Some(Action::Project { .. })) {
                    if guest.sheet != Some(Sheet::Projects) {
                        guest.link.send(&Update::Result {
                            id,
                            outcome: Outcome::Changed,
                        });
                        return;
                    }
                    guest.projects = None;
                    guest.due_ns = 0;
                }
                let offer = guest.offer.clone();
                let call = Call {
                    phone: &phone,
                    id: &id,
                    dir,
                    offer: &offer,
                    notify,
                };
                if let Some(outcome) = self.action(s, call, action) {
                    self.guests[at].link.send(&Update::Result { id, outcome })
                }
            }
        }
    }

    fn ask_id(&self, q: &Question) -> String {
        format!("{}-{}", self.boot, q.serial)
    }

    /// Names the run of a thread. Nothing else ever has the same name.
    fn run(&self, s: &State, thread: u64) -> String {
        let began = s.stage.began_ns.get(&thread);
        began.map_or(String::new(), |at| format!("{}-{at}", self.boot))
    }

    /// Tells the phones what has changed.
    fn report(&mut self, s: &mut State, dir: &str, now: u64, notify: &Notify) -> Option<u64> {
        if s.phones.list.is_empty() {
            self.began.clear();
            self.changed.clear();
            return None;
        }
        self.began.retain(|id, _| {
            if s.stage.began_ns.contains_key(id) {
                return true;
            }
            self.changed.insert(*id, s.now_ms);
            false
        });
        for &id in &s.stage.saves {
            self.changed.insert(id, s.now_ms);
        }
        for (&id, &at) in &s.stage.began_ns {
            let began = self.began.entry(id).or_default();
            if began.0 != at || began.1 == 0 {
                let ago = now.saturating_sub(at) / 1_000_000;
                *began = (at, s.now_ms.saturating_sub(ago))
            }
        }
        if self.guests.is_empty() {
            return None;
        }
        let ids = s.stage.threads.iter().map(|t| t.id);
        let unknown = ids.filter(|id| !self.changed.contains_key(id)).take(64);
        for id in unknown.collect::<Vec<_>>() {
            let file = std::fs::metadata(format!("{dir}/{id}.json"));
            let at = file.and_then(|meta| meta.modified()).ok();
            let at = at.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
            self.changed
                .insert(id, at.map_or(id, |at| at.as_millis() as u64));
        }
        let mut rows = None;
        let mut projects = None;
        let mut due = Some(self.catalogue.refresh(s, now, notify));
        let mut guests = take(&mut self.guests);
        for guest in &mut guests {
            if let Some(search) = &mut guest.search
                && let Some(update) = search.poll(s, dir, notify)
            {
                guest.search = None;
                guest.link.send(&update)
            }
            guest.queries.retain(|(id, worker)| {
                let Some(result) = finished(worker) else {
                    return true;
                };
                let found = result
                    .unwrap_or_else(|_| Found::Nothing(t!("Could not read the file.").into()));
                guest.link.send(&Update::Found {
                    id: id.clone(),
                    found,
                });
                false
            });
            if let Some(Sheet::Changes(thread)) = guest.sheet
                && let Some(review) = &mut guest.review
            {
                if s.stage.find(thread).is_none() {
                    guest.sheet = None;
                    guest.review = None;
                    guest.link.send(&Update::Missing { thread });
                } else if let Some(at) = review.poll(s, thread, now, notify, &self.marks) {
                    due = Some(due.map_or(at, |v| v.min(at)))
                }
            }
            // The writer wakes the application once everything has left.
            if !guest.link.idle() {
                continue;
            }
            if now < guest.due_ns {
                due = Some(due.map_or(guest.due_ns, |at| at.min(guest.due_ns)));
                continue;
            }
            guest.due_ns = now + PACE_NS;
            if !Arc::ptr_eq(&guest.offer, &self.catalogue.offer)
                && guest.offer != self.catalogue.offer
            {
                guest.offer = self.catalogue.offer.clone();
                guest.link.send(&Update::Offer((*guest.offer).clone()))
            }
            if guest.sheet == Some(Sheet::Projects) {
                let projects = projects.get_or_insert_with(|| projects::list(s));
                if guest.projects.as_ref() != Some(projects) {
                    guest.projects = Some(projects.clone());
                    guest.link.send(&Update::Projects {
                        projects: projects.clone(),
                    })
                }
            }
            if guest.sheet == Some(Sheet::Usage) {
                let meters = usage::meters(s);
                if guest.meters.as_ref() != Some(&meters) {
                    guest.meters = Some(meters.clone());
                    guest.link.send(&Update::Usage { meters })
                }
            }
            if let (Some(review), Some(Sheet::Changes(thread))) = (&mut guest.review, &guest.sheet)
                && let Some(update) = review.update(s, *thread)
            {
                guest.link.send(&update)
            }
            let rows = rows.get_or_insert_with(|| self.rows(s));
            if guest.rows.as_ref() != Some(rows) {
                guest.rows = Some(rows.clone());
                guest.link.send(&Update::Threads {
                    now_ms: s.now_ms,
                    rows: rows.clone(),
                })
            }
            if let Some((thread, wanted)) = guest.watch {
                let page = guest.page.get_or_insert_default();
                match self.page(s, dir, thread, wanted, page) {
                    Some(Some(update)) => guest.link.send(&update),
                    Some(None) => {}
                    None => {
                        guest.watch = None;
                        guest.link.send(&Update::Missing { thread })
                    }
                }
            }
        }
        self.guests = guests;
        due
    }
}

fn file(s: &State) -> String {
    format!("{}/phones.json", s.page.data)
}

/// Returns nothing when there is no file.
fn read(path: &str) -> std::io::Result<Option<Kept>> {
    let text = match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        text => text?,
    };
    let kept: Kept = serde_json::from_slice(&text)?;
    Identity::parse(&kept.key).ok_or(std::io::ErrorKind::InvalidData)?;
    Ok(Some(kept))
}

fn host_name() -> String {
    #[cfg(unix)]
    {
        let mut name = [0u8; 256];
        // SAFETY: The buffer is writable and its last byte stays zero.
        unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) };
        let end = name.iter().position(|&b| b == 0).unwrap_or_default();
        String::from_utf8_lossy(&name[..end]).into_owned()
    }
    #[cfg(not(unix))]
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

pub fn computer_name() -> String {
    let name = host_name();
    let name = name.split('.').next().unwrap_or_default();
    if name.is_empty() {
        t!("Computer").into()
    } else {
        name.into()
    }
}

/// The addresses under which phones may find this computer, the most likely one first. The relay
/// comes before or after them.
fn addresses(port: u16, before: Option<&str>, after: Option<&str>) -> Vec<String> {
    let mut found = own_addresses();
    // Choosing a route sends nothing, the address is one for documents.
    let main = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
        socket.connect("192.0.2.1:9")?;
        socket.local_addr()
    });
    let main = main.map(|address| address.ip()).ok();
    let range = |ip: &std::net::Ipv4Addr| match ip.octets() {
        [192, 168, ..] => 0,
        [10, ..] => 1,
        [172, 16..32, ..] => 2,
        // Tailscale and other private networks between places.
        [100, 64..128, ..] => 3,
        _ => 4,
    };
    // An address for tests of networks belongs to a proxy on this computer.
    found.retain(|(_, ip)| {
        !ip.is_loopback() && !ip.is_link_local() && !matches!(ip.octets(), [198, 18 | 19, ..])
    });
    found.sort_by_key(|(card, ip)| (!card, main != Some((*ip).into()), range(ip)));
    let mut seen = HashSet::new();
    found.retain(|(_, ip)| seen.insert(*ip));
    found.truncate(4);
    let mut all: Vec<_> = found.iter().map(|(_, ip)| format!("{ip}:{port}")).collect();
    let name = host_name();
    if let Some(name) = name.split('.').next().filter(|name| !name.is_empty()) {
        all.push(format!("{name}.local:{port}"))
    }
    if let Some(relay) = before {
        all.insert(0, relay.into())
    }
    all.extend(after.map(String::from));
    all
}

/// The relay that the user wants, their own one or the one of Nimbeam.
fn relay(p: &nimbeam_core::Prefs) -> Option<&str> {
    let own = Some(p.relay_address.as_str()).filter(|a| !a.is_empty());
    p.relay.then(|| own.unwrap_or(RELAY))
}

/// The addresses of this computer, each with whether a network card has it and not a tunnel or the
/// bridge of a virtual machine.
#[cfg(unix)]
fn own_addresses() -> Vec<(bool, std::net::Ipv4Addr)> {
    let mut found = Vec::new();
    let mut list = std::ptr::null_mut();
    // SAFETY: The list is read while it is allocated and freed once.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return found;
        }
        let mut at = list;
        while let Some(item) = at.as_ref() {
            let up = item.ifa_flags & libc::IFF_UP as libc::c_uint != 0;
            if up
                && let Some(address) = item.ifa_addr.as_ref()
                && i32::from(address.sa_family) == libc::AF_INET
            {
                let address = item.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                let name = std::ffi::CStr::from_ptr(item.ifa_name).to_bytes();
                let card = [b"en", b"et", b"wl"]
                    .iter()
                    .any(|kind| name.starts_with(*kind));
                found.push((card, u32::from_be(address.sin_addr.s_addr).into()))
            }
            at = item.ifa_next
        }
        libc::freeifaddrs(list)
    }
    found
}

#[cfg(not(unix))]
fn own_addresses() -> Vec<(bool, std::net::Ipv4Addr)> {
    use std::net::{IpAddr, ToSocketAddrs};
    let found = (host_name(), 0).to_socket_addrs().into_iter().flatten();
    let found = found.filter_map(|address| match address.ip() {
        IpAddr::V4(ip) => Some((true, ip)),
        IpAddr::V6(_) => None,
    });
    found.collect()
}
