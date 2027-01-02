use crate::*;
use serde_json::Value;

/// A coding agent Nimbeam can run. Saved threads refer to agents by name and by `index`.
#[derive(
    Clone, Debug, PartialEq, Eq, Copy, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum Agent {
    #[default]
    Claude,
    Codex,
    Antigravity,
    OpenCode,
    Gemini,
    Copilot,
    Grok,
    DeepSeek,
    WorkBuddy,
    Kimi,
    Qwen,
    Qoder,
    TRAE,
    MiniMax,
    Pi,
    PiRust,
    /// A program the user has added, with its number.
    #[serde(untagged)]
    Custom(#[serde(with = "super::custom::custom_name")] u64),
}

/// Every known agent, in the order the interface shows them.
pub const ENSEMBLE: [Agent; 16] = [
    Agent::Claude,
    Agent::Codex,
    Agent::Antigravity,
    Agent::OpenCode,
    Agent::Gemini,
    Agent::Copilot,
    Agent::Grok,
    Agent::DeepSeek,
    Agent::WorkBuddy,
    Agent::Kimi,
    Agent::Qwen,
    Agent::Qoder,
    Agent::TRAE,
    Agent::MiniMax,
    Agent::Pi,
    Agent::PiRust,
];

/// What Nimbeam needs to know to run one agent. Each agent has a file that fills this in.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub label: &'static str,
    /// The program to start, which is also the agent's name in a score.
    pub program: &'static str,
    /// The page that tells how to install the program.
    pub install: &'static str,
    /// The command line that installs the program on macOS and Linux, and the one on Windows.
    pub installer: [&'static str; 2],
    /// The names of desktop apps of the same maker, which do not replace the program.
    pub apps: &'static [&'static str],
    /// Arguments that start one turn.
    pub arguments: fn(Job) -> Vec<String>,
    /// The session modes for a run that may edit and for one that may not, best first.
    pub edit_modes: &'static [&'static str],
    pub read_modes: &'static [&'static str],
    /// Arguments that sign the user in. Without any, the program's own interface does it.
    pub sign_in: &'static [&'static str],
    /// What the user types there to sign in.
    pub sign_in_word: &'static str,
    /// Arguments that end with code 0 when the user is signed in and with 1 when not.
    pub signed_in: &'static [&'static str],
    /// Arguments that sign the user out.
    pub sign_out: &'static [&'static str],
    /// The variable that names the folder of an account. Without one the agent has a single account.
    pub account_var: &'static str,
    /// Variables that would replace the sign-in of an account.
    pub token_vars: &'static [&'static str],
    /// What standard input receives first.
    pub opening: fn(Job) -> String,
    /// The line that answers an ask.
    pub reply: fn(Ask, Answer) -> String,
    /// Turns one line of output, parsed as JSON, into events. The job keeps what later lines need.
    pub decode: fn(serde_json::Value, &mut Job, &mut Vec<Event>),
}

impl Agent {
    pub fn profile(self) -> Profile {
        match self {
            Self::Claude => super::claude::claude_profile(),
            Self::Codex => super::codex::codex_profile(),
            Self::Antigravity => super::antigravity::antigravity_profile(),
            Self::OpenCode => super::opencode::opencode_profile(),
            Self::Gemini => super::gemini::gemini_profile(),
            Self::Copilot => super::copilot::copilot_profile(),
            Self::Grok => super::grok::grok_profile(),
            Self::DeepSeek => super::deepseek::deepseek_profile(),
            Self::WorkBuddy => super::workbuddy::workbuddy_profile(),
            Self::Kimi => super::kimi::kimi_profile(),
            Self::Qwen => super::qwen::qwen_profile(),
            Self::Qoder => super::qoder::qoder_profile(),
            Self::TRAE => super::trae::trae_profile(),
            Self::MiniMax => super::minimax::minimax_profile(),
            Self::Pi => super::pi::pi_profile(),
            Self::PiRust => super::pi_rust::pi_rust_profile(),
            Self::Custom(_) => super::custom::custom_profile(self),
        }
    }

    /// Position of the agent's data in saved threads.
    pub fn index(self) -> usize {
        ENSEMBLE.iter().position(|&a| a == self).unwrap_or(255)
    }

    /// The number under which a thread keeps what an account knows. An added agent has its own.
    pub(crate) fn place(self, account: u64) -> u64 {
        match self {
            Self::Custom(id) => id,
            _ => account,
        }
    }

    /// What the agent is called in a score.
    pub fn name(self) -> &'static str {
        match self {
            Self::Custom(_) => self.label(),
            _ => self.program(),
        }
    }

    pub fn label(self) -> &'static str {
        self.profile().label
    }

    pub fn program(self) -> &'static str {
        self.profile().program
    }

    /// What the user types in a terminal.
    pub fn command(self) -> &'static str {
        match self {
            Self::PiRust => "pi",
            _ => self.program(),
        }
    }

    /// The command line that installs the program on this system.
    pub fn install_line(self) -> &'static str {
        self.profile().installer[usize::from(cfg!(windows))]
    }

    pub fn parse(name: &str) -> Option<Self> {
        let wanted = name.trim();
        // Kelvin sign and long s also fold to ASCII letters.
        let matches = |label: &str| {
            if wanted.is_ascii() {
                return wanted.eq_ignore_ascii_case(label);
            }
            wanted
                .chars()
                .map(|c| match c {
                    'K' => 'k',
                    'ſ' => 's',
                    _ => c.to_ascii_lowercase(),
                })
                .eq(label.chars().map(|c| c.to_ascii_lowercase()))
        };
        ENSEMBLE
            .into_iter()
            .find(|a| matches(a.program()) || matches(a.label()))
            .or_else(|| super::custom::custom_named(matches))
    }
}

pub fn decode(job: &mut Job, line: &str) -> Vec<Event> {
    let mut out = Vec::new();
    decode_line(job, line, &mut out);
    out
}

pub(crate) fn decode_line(job: &mut Job, line: &str, out: &mut Vec<Event>) -> bool {
    if job.seat.agent != Agent::Pi {
        return super::wire::decode_request(job, line, out);
    }
    let Ok(v @ serde_json::Value::Object(_)) = serde_json::from_str(line) else {
        return false;
    };
    (job.seat.agent.profile().decode)(v, job, out);
    true
}

pub(crate) fn settle_message(job: &mut Job, out: &mut Vec<Event>) {
    if !job.said.is_empty() {
        out.push(Event::Message(std::mem::take(&mut job.said)));
    }
}

pub(crate) fn encode<T: serde::Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

pub(crate) fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn value_len(v: &Value) -> usize {
    match v {
        Value::Object(m) => m.len(),
        Value::Array(a) => a.len(),
        Value::String(s) => s.len(),
        _ => 0,
    }
}

pub(crate) fn take_text(v: &mut Value, field: &str) -> String {
    match v.get_mut(field).map(Value::take) {
        Some(Value::String(s)) => s,
        _ => String::new(),
    }
}
