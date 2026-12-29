use super::*;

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
    /// The threads that are open on a phone.
    pub watched: HashSet<u64>,
    pub workflows: HashMap<u64, String>,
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
    pub fn sender(&self, id: u64) -> &str {
        let i = self.stage.find(id);
        i.map_or("Another thread", |i| &self.stage.threads[i].title)
    }
}

pub enum PhonesMsg {
    Turn,
    Add,
    CopyLink,
    Remove(usize),
}

pub fn update_phones(s: &mut State, action: PhonesMsg) {
    match action {
        PhonesMsg::Turn => {
            s.settings.prefs.phones = !s.settings.prefs.phones;
            s.phones.problem.clear();
            s.save_settings = true
        }
        PhonesMsg::Add => s.phones.adding = true,
        PhonesMsg::CopyLink => s.copy = Some(s.phones.link.clone()),
        PhonesMsg::Remove(i) => {
            if i < s.phones.list.len() {
                let phone = s.phones.list.remove(i);
                s.phones.removed.push(phone.key)
            }
        }
    }
}

pub fn last_seen(phone: &PairedPhone, now_ms: u64) -> String {
    let minutes = now_ms.saturating_sub(phone.seen_ms) / 60_000;
    match minutes {
        0 => "Just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => format!("{} d ago", minutes / 1440),
    }
}
