//! Holds the connections to the computers that this one controls.

use super::Notify;
use crate::{Remote, State, computer_name};
use nimbeam_link::{
    Identity, Invitation, Known, Phone, Request, Sheet, Target, from_hex,
    session::{Parted, Session},
    to_hex,
};
use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

/// The shortest time between two writes of the drafts.
const PACE_NS: u64 = 1_000_000_000;
/// How long a pairing may take before the popup says that nothing answers.
const PATIENCE_NS: u64 = 8_000_000_000;

#[derive(Default)]
pub struct RemoteWork {
    loaded: bool,
    /// The connections by the key of the computer.
    links: HashMap<String, Phone>,
    /// The computer that has not accepted the invitation yet, and since when it is asked.
    pairing: Option<(Remote, Phone, u64)>,
    written_ns: u64,
}

fn file(s: &State) -> String {
    format!("{}/computers.json", s.page.data)
}

fn connect(key: &str, target: Target, notify: &Notify) -> Option<Phone> {
    let own = Known {
        name: computer_name(),
        kind: "desktop".into(),
    };
    Phone::start(Identity::parse(key)?, target, own, notify.clone()).ok()
}

fn drafts(session: &Session) -> BTreeMap<u64, String> {
    let texts = session.drafts.iter();
    let texts = texts.filter(|(_, draft)| !draft.text.trim().is_empty());
    let texts = texts.map(|(thread, draft)| (thread.unwrap_or_default(), draft.text.clone()));
    texts.collect()
}

impl RemoteWork {
    /// Returns when it wants to run again.
    pub fn tick(&mut self, s: &mut State, now: u64, notify: &Notify) -> Option<u64> {
        if !self.loaded {
            self.loaded = true;
            let text = std::fs::read(file(s)).unwrap_or_default();
            s.remotes.list = serde_json::from_slice(&text).unwrap_or_default();
            for remote in &mut s.remotes.list {
                remote.session.computer.clone_from(&remote.name);
                for (thread, text) in &remote.drafts {
                    let draft = remote
                        .session
                        .drafts
                        .entry((*thread != 0).then_some(*thread));
                    draft.or_default().text.clone_from(text)
                }
            }
        }
        let late = self.pair(s, now, notify);
        let list = &mut s.remotes.list;
        self.links
            .retain(|computer, _| list.iter().any(|r| r.computer == *computer));
        let mut removed = None;
        for remote in list.iter_mut() {
            if !self.links.contains_key(&remote.computer) {
                let computer = from_hex(&remote.computer).and_then(|key| key.try_into().ok());
                let target = computer.map(|computer| Target {
                    computer,
                    addresses: remote.addresses.clone(),
                    secret: None,
                });
                let link = target.and_then(|target| connect(&remote.key, target, notify));
                let Some(link) = link else { continue };
                self.links.insert(remote.computer.clone(), link);
            }
            let link = &self.links[&remote.computer];
            while let Some(event) = link.event() {
                remote.session.hear(event, Duration::from_nanos(now))
            }
            if remote.session.parted.take() == Some(Parted::Removed) {
                removed = Some(remote.computer.clone())
            }
            s.remotes.changed |= settle(remote);
            for mut request in remote.session.out.drain(..) {
                if let Request::Show { sheet } = &mut request {
                    // The limits of the other computer are not shown here.
                    sheet.take_if(|sheet| *sheet == Sheet::Usage);
                }
                link.send(request)
            }
        }
        if let Some(computer) = removed
            && let Some(i) = list.iter().position(|r| r.computer == computer)
        {
            s.notice = format!("{} no longer lets this computer in.", list.remove(i).name);
            s.remotes.changed = true
        }
        let typed = s.remotes.list.iter();
        let typed = typed.fold(false, |all, r| all | (drafts(&r.session) != r.drafts));
        if s.remotes.changed || typed && now >= self.written_ns + PACE_NS {
            self.written_ns = now;
            self.save(s)
        } else if typed {
            return Some(late.map_or(self.written_ns + PACE_NS, |at| {
                at.min(self.written_ns + PACE_NS)
            }));
        }
        late
    }

    /// Asks a new computer to let this one in, for as long as the popup is open.
    fn pair(&mut self, s: &mut State, now: u64, notify: &Notify) -> Option<u64> {
        if s.remotes.adding.is_none() {
            s.remotes.invitation = None;
            s.remotes.pairing = false
        }
        if let Some(invitation) = s.remotes.invitation.take() {
            self.pairing = begin(invitation, now, notify);
            s.remotes.pairing = self.pairing.is_some();
            if self.pairing.is_none() {
                s.remotes.problem = "The connection could not be started."
            }
        } else if !s.remotes.pairing {
            self.pairing = None
        }
        let (remote, link, since) = self.pairing.as_mut()?;
        while let Some(event) = link.event() {
            remote.session.hear(event, Duration::from_nanos(now))
        }
        if remote.session.parted.is_some() {
            s.remotes.problem = "This link is no longer valid. Copy a new one.";
            s.remotes.pairing = false;
            self.pairing = None
        } else if remote.session.addresses.is_some() {
            let (mut remote, link, _) = self.pairing.take()?;
            settle(&mut remote);
            self.links.insert(remote.computer.clone(), link);
            s.remotes.list.retain(|r| r.computer != remote.computer);
            s.remotes.list.push(remote);
            s.remotes.adding = None;
            s.remotes.pairing = false;
            s.remotes.changed = true
        } else if now < *since + PATIENCE_NS {
            return Some(*since + PATIENCE_NS);
        } else {
            s.remotes.problem = "No answer yet. Both computers need the same network."
        }
        None
    }

    /// Writes what is typed or changed and not on the disk yet.
    pub fn save(&self, s: &mut State) {
        if !self.loaded {
            return;
        }
        let mut changed = std::mem::take(&mut s.remotes.changed);
        for remote in &mut s.remotes.list {
            let drafts = drafts(&remote.session);
            if drafts != remote.drafts {
                remote.drafts = drafts;
                changed = true
            }
        }
        if !changed {
            return;
        }
        let text = serde_json::to_string(&s.remotes.list).unwrap_or_default();
        if nimbeam_core::write_whole(&file(s), &text).is_err() {
            s.notice = "The list of computers could not be saved.".into()
        }
    }
}

fn begin(invitation: Invitation, now: u64, notify: &Notify) -> Option<(Remote, Phone, u64)> {
    let remote = Remote {
        key: Identity::new().ok()?.text(),
        computer: to_hex(&invitation.computer),
        addresses: invitation.addresses.clone(),
        ..Remote::default()
    };
    let link = connect(&remote.key, invitation.into(), notify)?;
    Some((remote, link, now))
}

/// Takes over the name and the addresses that a computer has told. Says whether they are new.
fn settle(remote: &mut Remote) -> bool {
    let Some(addresses) = remote.session.addresses.take() else {
        return false;
    };
    let mut new = remote.name != remote.session.computer;
    remote.name.clone_from(&remote.session.computer);
    if !addresses.is_empty() && addresses != remote.addresses {
        remote.addresses = addresses;
        new = true
    }
    new
}
