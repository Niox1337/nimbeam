use super::*;
use nimbeam_locale::t;

/// A phone that may connect.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairedPhone {
    /// Its public key as text.
    pub key: String,
    pub name: String,
    pub kind: String,
    pub added_ms: u64,
    pub seen_ms: u64,
}

#[derive(Default)]
pub struct Phones {
    pub list: Vec<PairedPhone>,
    /// The keys of the phones that are connected.
    pub online: HashSet<String>,
    /// Whether the popup with the code is open. Phones can connect while it is.
    pub adding: bool,
    /// The link in the code, once there is one.
    pub link: String,
    pub problem: String,
    /// Whether the relay has a connection to this computer.
    pub relayed: bool,
    /// The threads that are open on a phone.
    pub watched: HashSet<u64>,
    pub workflows: HashMap<u64, String>,
    /// The folders that phones have chosen for new threads, the last one first, each with the key
    /// of its phone.
    pub folders: Vec<(String, String)>,
    pub removed: Vec<String>,
}

impl State {
    pub fn phone_setup(&self, i: usize) -> Setup {
        let t = &self.stage.threads[i];
        let mut setup = t.setup();
        if let Some(workflow) = self.phones.workflows.get(&t.id) {
            setup.workflow.clone_from(workflow)
        }
        setup
    }

    /// The name of the thread a prompt comes from.
    /// Who wrote a prompt of the thread `own`. An agent can also write to itself.
    pub fn sender(&self, own: &Thread, id: u64) -> &str {
        if own.id == id {
            return own.conductor.label();
        }
        let i = self.stage.find(id);
        i.map_or(t!("Another thread"), |i| &self.stage.threads[i].title)
    }
}

pub enum PhonesMsg {
    Turn,
    Relay,
    Choose,
    Add,
    CopyLink,
    /// Removes the phone with this public key.
    Remove(String),
}

pub fn update_phones(s: &mut State, action: PhonesMsg) {
    match action {
        PhonesMsg::Turn => {
            s.settings.prefs.phones = !s.settings.prefs.phones;
            s.phones.problem.clear();
            s.save_settings = true
        }
        PhonesMsg::Relay => {
            s.settings.prefs.relay = !s.settings.prefs.relay;
            s.save_settings = true
        }
        PhonesMsg::Choose => {
            s.settings.prefs.phones_choose = !s.settings.prefs.phones_choose;
            s.save_settings = true
        }
        PhonesMsg::Add => s.phones.adding = true,
        PhonesMsg::CopyLink => s.copy = Some(s.phones.link.clone()),
        PhonesMsg::Remove(key) => {
            if let Some(i) = s.phones.list.iter().position(|p| p.key == key) {
                s.phones.list.remove(i);
                s.phones.removed.push(key)
            }
        }
    }
}

pub fn last_seen(phone: &PairedPhone, now_ms: u64) -> String {
    let minutes = now_ms.saturating_sub(phone.seen_ms) / 60_000;
    match minutes {
        0 => t!("Just now").into(),
        1..60 => t!("{minutes} min ago", minutes),
        60..1440 => t!("{hours} h ago", hours = minutes / 60),
        _ => t!("{days} d ago", days = minutes / 1440),
    }
}
