use crate::*;
use nimbeam_core::{Agent, keyed, prepare_codex_account, valid_token};
use nimbeam_locale::t;
pub enum KeyMsg {
    Open,
    Type(Vec<u8>),
    Paste,
    Backspace,
    Save,
    Edit,
    Ask,
    Delete,
    Cancel,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum KeyStatus {
    #[default]
    Unknown,
    Missing,
    Stored,
    Unavailable,
}
#[derive(Default)]
pub struct Keys {
    pub(crate) input: Vec<u8>,
    pub paste: bool,
    pub status: KeyStatus,
    pub editing: bool,
    pub confirming: bool,
    pub busy: bool,
    pub action: Option<(Agent, KeyAction)>,
    /// The access that runs while the keys are busy.
    pub running: (Agent, KeyAction),
    /// The agent whose popup the status belongs to.
    pub shown: Option<Agent>,
    pub fresh: Option<u64>,
}
impl Drop for Keys {
    fn drop(&mut self) {
        wipe(&mut self.input)
    }
}
impl State {
    /// The agent whose key can be edited in the open popup.
    pub fn key_popup(&self) -> Option<Agent> {
        let open = self.in_settings && self.page.section == Section::Agents;
        self.popup.filter(|&a| open && keyed(a).is_some())
    }
    pub fn key_target(&self, agent: Agent) -> &'static str {
        match self.keys.status {
            KeyStatus::Unavailable => "sign",
            _ if self.keys.confirming => "cancel",
            KeyStatus::Stored => "remove",
            _ if !self.keys.editing && !self.stage.usage.key(agent).environment.is_empty() => {
                "edit"
            }
            _ => "field",
        }
    }
}
impl Keys {
    pub fn dismiss(&mut self) {
        if !matches!(self.action, Some((_, KeyAction::Save))) {
            wipe(&mut self.input)
        }
        self.editing = false;
        self.confirming = false;
        self.paste = false;
        self.status = KeyStatus::Unknown
    }
    pub fn input_len(&self) -> usize {
        self.input.len()
    }
}
pub fn key_text(s: &mut State, text: &[u8]) {
    if s.key_popup().is_none()
        || s.keys.busy
        || s.keys.status != KeyStatus::Missing
        || s.keys.action.is_some()
    {
        return;
    }
    if !valid_token(text) || s.keys.input.len() + text.len() > 4096 {
        wipe(&mut s.keys.input);
        s.notice = t!("Invalid API key.").into();
        return;
    }
    if s.keys.input.is_empty() {
        s.keys.input.reserve_exact(4096)
    }
    s.keys.input.extend_from_slice(text)
}
pub fn update_keys(s: &mut State, msg: KeyMsg) {
    match msg {
        KeyMsg::Open => {
            s.meters.open = None;
            s.show_section(Section::Agents);
            s.popup = Some(Agent::DeepSeek);
            s.focus = Some(Focus::Menu(Agent::DeepSeek.program()))
        }
        KeyMsg::Type(mut text) => {
            key_text(s, &text);
            wipe(&mut text)
        }
        KeyMsg::Paste => s.keys.paste = true,
        KeyMsg::Backspace => {
            if let Some(last) = s.keys.input.last_mut() {
                *last = 0;
                std::hint::black_box(last);
                s.keys.input.pop();
            }
        }
        KeyMsg::Edit => {
            s.keys.editing = true;
            s.focus = Some(Focus::Menu("field"))
        }
        KeyMsg::Ask => {
            s.keys.confirming = true;
            s.focus = Some(Focus::Menu("cancel"))
        }
        KeyMsg::Cancel => {
            s.keys.confirming = false;
            s.focus = Some(Focus::Menu("remove"))
        }
        KeyMsg::Save => {
            let Some(agent) = s.key_popup() else { return };
            if s.keys.busy || s.keys.status != KeyStatus::Missing {
                return;
            }
            if s.keys.input.is_empty() {
                s.notice = t!("Enter an API key.").into();
                return;
            }
            s.keys.action = Some((agent, KeyAction::Save))
        }
        KeyMsg::Delete => {
            let Some(agent) = s.key_popup() else { return };
            if !s.keys.confirming || s.keys.status != KeyStatus::Stored || s.keys.busy {
                return;
            }
            s.keys.confirming = false;
            s.keys.action = Some((agent, KeyAction::Delete))
        }
    }
}
pub fn finish_key(s: &mut State, mut work: KeyWork) {
    s.keys.busy = false;
    let Some(m) = keyed(work.agent) else { return };
    let open = s.key_popup() == Some(m.agent);
    let key = s.stage.usage.key_mut(m.agent);
    key.wanted = false;
    key.ready = true;
    if let Some(err) = work.error {
        let reading = work.action == KeyAction::Read;
        if open {
            wipe(&mut s.keys.input);
            if reading {
                s.keys.status = KeyStatus::Unavailable
            }
        } else if reading && err != CredentialError::AccessDenied && !s.stage.available.contains(&m)
        {
            return;
        }
        s.notice = match err {
            CredentialError::InvalidSecret => t!("Invalid API key."),
            CredentialError::AccessDenied => t!("Credential store locked or access denied."),
            CredentialError::Unsupported => {
                if cfg!(target_os = "linux") {
                    t!("libsecret is unavailable.")
                } else {
                    t!("Credential store unavailable.")
                }
            }
            _ => {
                if cfg!(target_os = "linux") {
                    t!("Secret Service unavailable or locked.")
                } else {
                    t!("Could not access the credential store.")
                }
            }
        }
        .into();
        return;
    }
    if open {
        s.keys.status = if work.bytes.is_empty() {
            KeyStatus::Missing
        } else {
            KeyStatus::Stored
        };
        if s.keys.status == KeyStatus::Stored {
            wipe(&mut s.keys.input)
        }
    }
    let key = s.stage.usage.key_mut(m.agent);
    wipe(&mut key.stored);
    key.stored = std::mem::take(&mut work.bytes);
    if work.action != KeyAction::Read {
        s.keys.editing = false;
        s.stage.usage.accounts.remove(&m.key());
        if s.stage.available.contains(&m) {
            s.stage.usage.request(m)
        }
    }
}
pub fn prepare_account(s: &mut State) {
    if let Some(id) = s.keys.fresh.take()
        && prepare_codex_account(id).is_err()
    {
        s.settings.accounts.retain(|a| a.id != id);
        s.naming = None;
        s.offer();
        s.notice = t!("Could not prepare secure sign-in for Codex.").into()
    }
}
