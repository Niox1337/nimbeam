//! The other computers that this one controls, over the connection that phones use.

use super::*;
use nimbeam_link::{
    Invitation,
    session::{Photo, Session},
};
use nimbeam_locale::t;

/// A computer that lets this one in.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Remote {
    /// The keys of this computer for the other one.
    pub key: String,
    /// The public key of the other computer.
    pub computer: String,
    pub name: String,
    pub addresses: Vec<String>,
    /// The unsent text by thread, with 0 for the next new one.
    #[serde(default)]
    pub drafts: BTreeMap<u64, String>,
    #[serde(skip)]
    pub session: Session,
}

#[derive(Default)]
pub struct Remotes {
    pub list: Vec<Remote>,
    /// The computer whose page is open.
    pub open: Option<String>,
    /// The computers whose threads are hidden in the sidebar.
    pub folded: HashSet<String>,
    /// The link in the popup that adds a computer.
    pub adding: Option<String>,
    /// The invitation to accept next.
    pub invitation: Option<Invitation>,
    /// Whether the popup waits for the other computer.
    pub pairing: bool,
    pub problem: &'static str,
    /// Whether the list has to be saved.
    pub changed: bool,
}

pub enum RemotesMsg {
    Add,
    Link(String),
    Pair,
    Forget(String),
    Fold(String),
    /// Shows a thread of a computer, or the page for a new one.
    Open(String, Option<u64>),
}

impl State {
    /// The position of the computer whose page is shown.
    pub fn remote(&self) -> Option<usize> {
        let open = self.remotes.open.as_ref().filter(|_| !self.in_settings)?;
        self.remotes.list.iter().position(|r| r.computer == *open)
    }

    /// Leaves the page of a computer, which then no longer sends the thread.
    pub fn leave_remote(&mut self) {
        let Some(open) = self.remotes.open.take() else {
            return;
        };
        if let Some(r) = self.remotes.list.iter_mut().find(|r| r.computer == open) {
            r.session.show(None)
        }
    }
}

/// Whether a message of a shortcut still makes sense on the page of another computer.
pub fn reaches_remote(msg: &Msg) -> bool {
    matches!(
        msg,
        Msg::New | Msg::Dismiss | Msg::Preference(_) | Msg::Timeline(_)
    )
}

pub fn update_remotes(s: &mut State, msg: RemotesMsg) {
    match msg {
        RemotesMsg::Add => {
            s.remotes.problem = "";
            s.remotes.adding = Some(String::new())
        }
        RemotesMsg::Link(text) => {
            s.remotes.problem = "";
            s.remotes.pairing = false;
            s.remotes.adding = Some(text)
        }
        RemotesMsg::Pair => {
            let link = s.remotes.adding.as_deref().unwrap_or_default();
            s.remotes.invitation = Invitation::parse(link.trim());
            s.remotes.problem = if s.remotes.invitation.is_none() {
                t!("This is not a link from Nimbeam.")
            } else {
                ""
            }
        }
        RemotesMsg::Forget(computer) => {
            s.remotes.list.retain(|r| r.computer != computer);
            s.remotes.changed = true
        }
        RemotesMsg::Fold(computer) => {
            if !s.remotes.folded.remove(&computer) {
                s.remotes.folded.insert(computer);
            }
        }
        RemotesMsg::Open(computer, thread) => {
            s.update(Msg::New);
            s.remotes.open = Some(computer);
            if let Some(i) = s.remote() {
                let session = &mut s.remotes.list[i].session;
                session.show(thread);
                if thread.is_none() {
                    session.start()
                }
            }
        }
    }
}

/// Adds pictures to a prompt for another computer. Returns why some of them are missing.
pub fn attach_to_remote(
    session: &mut Session,
    pictures: impl IntoIterator<Item = Option<Vec<u8>>>,
) -> Option<&'static str> {
    /// The most pictures of a prompt.
    const MOST: usize = 8;
    let draft = session.drafts.entry(session.thread()).or_default();
    let mut problem = None;
    for bytes in pictures {
        if draft.photos.len() == MOST {
            return Some(t!("A prompt takes up to 8 pictures."));
        }
        let known = |bytes: &Vec<u8>| matches!(image_mime(bytes), Some("image/png" | "image/jpeg"));
        match bytes.filter(known) {
            Some(bytes) => draft.photos.push(Photo {
                file: String::new(),
                bytes,
                preview: None,
            }),
            None => {
                problem = Some(t!(
                    "Another computer takes PNG and JPEG pictures up to 10 MB."
                ))
            }
        }
    }
    problem
}
