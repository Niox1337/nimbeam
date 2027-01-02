use crate::*;
use nimbeam_locale::{mark, t};
use serde_json::Value;
use std::{
    cmp::Ordering,
    fs,
    io::{self, Read},
    process::Stdio,
};

const DAY_MS: u64 = 86_400_000;
/// The most bytes read of one answer.
const ANSWER_BYTES: u64 = 1024 * 1024;
const SOURCE: &str = "https://datasets-server.huggingface.co/filter?dataset=lmarena-ai%2Fleaderboard-dataset&split=latest&orderby=%22rank%22&length=100";
pub const RANKINGS_URL: &str = "https://huggingface.co/datasets/lmarena-ai/leaderboard-dataset";

/// What models are compared by.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Aspect {
    #[default]
    Coding,
    Web,
    Writing,
    Reasoning,
    Instructions,
    Office,
    Tools,
    Cost,
}

impl Aspect {
    pub const ALL: [Self; 8] = [
        Self::Coding,
        Self::Web,
        Self::Writing,
        Self::Reasoning,
        Self::Instructions,
        Self::Office,
        Self::Tools,
        Self::Cost,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Coding => mark!("Coding"),
            Self::Web => mark!("Web pages"),
            Self::Writing => mark!("Writing"),
            Self::Reasoning => mark!("Reasoning"),
            Self::Instructions => mark!("Instructions"),
            Self::Office => mark!("Office work"),
            Self::Tools => mark!("Tool use"),
            Self::Cost => mark!("Cost"),
        }
    }

    /// The kind of work a conductor calls by this name.
    pub(crate) fn of_work(name: &str) -> Option<Self> {
        let work = Self::ALL.into_iter().filter(|&a| a != Self::Cost);
        work.into_iter()
            .find(|a| a.label().eq_ignore_ascii_case(name.trim()))
    }

    /// The table, its category and the column with the value.
    fn board(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Coding => ("agent_capability", "code", "index_score"),
            Self::Web => ("webdev", "overall", "rating"),
            Self::Writing => (
                "text",
                "industry_writing_and_literature_and_language",
                "rating",
            ),
            Self::Reasoning => ("text", "hard_prompts", "rating"),
            Self::Instructions => ("text", "instruction_following", "rating"),
            Self::Office => ("agent_capability", "work", "index_score"),
            Self::Tools => ("agent_tool_efficiency", "overall", "index_score"),
            Self::Cost => ("agent", "overall", "cost_per_task_p50"),
        }
    }
}

/// A model at one effort with its value. That of `Aspect::Cost` is in US dollars for each task.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rank {
    pub name: String,
    pub effort: String,
    pub value: f64,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Board {
    pub aspect: Aspect,
    /// The day the values were published, such as `2026-12-23`.
    pub date: String,
    /// The best model is the first one.
    pub ranks: Vec<Rank>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Rankings {
    /// When every board was read.
    pub read_ms: u64,
    pub boards: Vec<Board>,
}

/// A model the user can run and its value.
#[derive(Clone, Debug, PartialEq)]
pub struct RankedModel {
    pub agent: Agent,
    pub model: String,
    pub name: String,
    pub effort: String,
    /// The value of the aspect. `Aspect::Cost` shows that of coding.
    pub score: Option<f64>,
    /// Where the score is between the lowest one of its board, 0, and the highest one, 1.
    pub share: f32,
    pub cost: Option<f64>,
}

impl RankedModel {
    pub fn choice(&self) -> Choice {
        Choice {
            agent: self.agent,
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
    }
}

/// How Orchestra chooses the models of its parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Policy {
    /// New models that are worth their price.
    #[default]
    Balanced,
    /// The highest score.
    Best,
}

/// The points of a score that make up for twice the price.
const PRICE_POINTS: f64 = 30.;

impl Policy {
    pub const ALL: [Self; 2] = [Self::Best, Self::Balanced];

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => t!("Balanced"),
            Self::Best => t!("Best"),
        }
    }

    /// The model for a kind of work out of these, which have the highest score first.
    pub fn choose(self, ranked: &[RankedModel]) -> Option<&RankedModel> {
        if self == Self::Best {
            return ranked.first();
        }
        let costs = ranked.iter().filter_map(|m| m.cost);
        let highest = costs.fold(1., f64::max);
        let worth = |m: &RankedModel| {
            let cost = m.cost.unwrap_or(highest).max(0.01);
            m.score.unwrap_or_default() - PRICE_POINTS * cost.log2()
        };
        let versions: Vec<_> = ranked.iter().map(|m| version(&m.name)).collect();
        let newest = |(line, number): &(String, Vec<u64>)| {
            let same = versions.iter().filter(|(of, _)| of == line);
            same.map(|(_, n)| n).max() == Some(number)
        };
        let new = ranked.iter().zip(&versions).filter(|(_, v)| newest(v));
        new.map(|(m, _)| m)
            .reduce(|a, b| if worth(b) > worth(a) { b } else { a })
    }
}

/// The name of a model without its numbers, and these numbers, such as `gptastra` and 6.3.
fn version(name: &str) -> (String, Vec<u64>) {
    let letters = name.chars().filter(|c| c.is_alphabetic());
    let numbers = name.split(|c: char| !c.is_ascii_digit());
    (
        letters.flat_map(char::to_lowercase).collect(),
        numbers.filter_map(|n| n.parse().ok()).collect(),
    )
}

/// The letters and digits that tell a model from another in the names of all programs.
fn model_key(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or_default();
    let name = name.split('[').next().unwrap_or_default().to_lowercase();
    let parts = name.split(|c: char| !c.is_ascii_alphanumeric());
    let dated = |p: &&str| p.len() == 8 && p.bytes().all(|b| b.is_ascii_digit());
    let extra = |p: &&str| matches!(*p, "claude" | "free");
    parts.filter(|p| !extra(p) && !dated(p)).collect()
}

/// The family and version of a ranked Claude model, such as `opus` and 5.6.
fn claude_version(name: &str) -> Option<(String, Vec<u32>)> {
    let name = name.strip_prefix("Claude ")?.to_lowercase();
    let (family, version) = name.split_once(' ')?;
    let version = version.split('.').map(|n| n.parse().ok());
    Some((family.into(), version.collect::<Option<_>>()?))
}

impl Rankings {
    pub fn board(&self, aspect: Aspect) -> Option<&Board> {
        self.boards.iter().find(|b| b.aspect == aspect)
    }

    pub fn fresh(&self, now_ms: u64) -> bool {
        self.read_ms > 0 && now_ms.saturating_sub(self.read_ms) < DAY_MS
    }

    /// The newest model that Claude Code runs for a name such as `opus`.
    fn newest(&self, family: &str) -> Option<&str> {
        let names = self.boards.iter().flat_map(|b| &b.ranks).map(|r| &r.name);
        let known = names.filter_map(|name| Some((claude_version(name)?, name)));
        let known = known.filter(|((of, _), _)| of == family);
        known.max().map(|(_, name)| name.as_str())
    }

    /// The ranked models of these lists, the best one first. A model is left out at an effort that
    /// its agent does not offer.
    pub fn choices(&self, aspect: Aspect, lists: &[Models]) -> Vec<RankedModel> {
        let Some(board) = self.board(aspect) else {
            return Vec::new();
        };
        let value = |aspect, rank: &Rank| {
            let ranks = &self.board(aspect)?.ranks;
            let same = |r: &&Rank| r.effort == rank.effort && r.name == rank.name;
            ranks.iter().find(same).map(|r| r.value)
        };
        let scored = if aspect == Aspect::Cost {
            Aspect::Coding
        } else {
            aspect
        };
        let scores = self.board(scored).map_or(&[][..], |b| &b.ranks);
        let high = scores.first().map_or(1., |r| r.value);
        let low = scores.last().map_or(0., |r| r.value);
        let known: Vec<Vec<_>> = lists
            .iter()
            .map(|l| {
                let keys = |m: &ModelItem| {
                    let unnamed = l.agent == Agent::Claude && m.name == m.id;
                    let newest = unnamed.then(|| self.newest(&m.id));
                    let newest = newest.flatten().unwrap_or(&m.name);
                    [model_key(&m.id), model_key(newest)]
                };
                l.names.iter().map(|m| (keys(m), m)).collect()
            })
            .collect();
        let mut found: Vec<RankedModel> = Vec::new();
        for rank in &board.ranks {
            let key = model_key(&rank.name);
            let (score, cost) = (value(scored, rank), value(Aspect::Cost, rank));
            for (list, names) in lists.iter().zip(&known) {
                let named = names.iter().find(|(keys, _)| keys.contains(&key));
                let Some(model) = named.map(|(_, m)| m.id.clone()) else {
                    continue;
                };
                let levels = list.levels(&model);
                let effort = if levels.is_empty() { "" } else { &rank.effort };
                let offered = effort.is_empty() || levels.iter().any(|l| l.id == effort);
                let twice = |m: &RankedModel| {
                    m.agent == list.agent && m.model == model && m.effort == effort
                };
                if offered && !found.iter().any(twice) {
                    let cost = if model.ends_with("free") {
                        Some(0.)
                    } else {
                        cost
                    };
                    found.push(RankedModel {
                        agent: list.agent,
                        model,
                        name: rank.name.clone(),
                        effort: effort.into(),
                        score,
                        share: score.map_or(0., |n| (n - low) / (high - low).max(1.)) as f32,
                        cost,
                    })
                }
            }
        }
        if aspect == Aspect::Cost {
            // A free model stands on the board with the price of its paid one.
            found.sort_by(|a, b| a.cost.partial_cmp(&b.cost).unwrap_or(Ordering::Equal))
        }
        found
    }
}

/// Splits `Claude Opus 5.6 (High)` into the model and its effort.
fn split_name(name: &str) -> (&str, String) {
    match name.strip_suffix(')').and_then(|n| n.rsplit_once(" (")) {
        Some((name, effort)) => (name, effort.to_lowercase()),
        None => (name, String::new()),
    }
}

pub(crate) fn read_board(aspect: Aspect, answer: &[u8]) -> Option<Board> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let column = aspect.board().2;
    let mut board = Board {
        aspect,
        ..Default::default()
    };
    for row in rows(&answer["rows"]) {
        let row = &row["row"];
        let (name, effort) = split_name(text_at(row, "model_name"));
        let Some(value) = row[column].as_f64().filter(|_| !name.is_empty()) else {
            continue;
        };
        if board.date.is_empty() {
            board.date = text_at(row, "leaderboard_publish_date").into()
        }
        board.ranks.push(Rank {
            name: name.into(),
            effort,
            value,
        })
    }
    let ranks = &mut board.ranks;
    if aspect == Aspect::Cost {
        ranks.sort_by(|a, b| a.value.total_cmp(&b.value))
    } else {
        ranks.sort_by(|a, b| b.value.total_cmp(&a.value))
    }
    (!ranks.is_empty()).then_some(board)
}

fn fetch_board(aspect: Aspect) -> io::Result<Board> {
    let (table, category, _) = aspect.board();
    let url = format!("{SOURCE}&config={table}&where=%22category%22%3D%27{category}%27");
    let mut cmd = super::usage::curl()?;
    cmd.args(["--disable", "--silent", "--fail", "--max-time", "40"])
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    super::use_proxy(&mut cmd);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut cmd,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    let mut child = cmd.spawn()?;
    let mut answer = Vec::new();
    let read = match child.stdout.take() {
        Some(out) => out.take(ANSWER_BYTES).read_to_end(&mut answer),
        None => Ok(0),
    };
    let status = child.wait()?;
    read?;
    let board = status.success().then(|| read_board(aspect, &answer));
    board.flatten().ok_or(io::ErrorKind::InvalidData.into())
}

/// Reads every board from the public dataset of Arena and keeps it in the data folder. A board
/// that cannot be read stays as it was. Every board that ends calls `step`.
pub fn fetch_rankings(
    dir: &str,
    mut kept: Rankings,
    now_ms: u64,
    step: &(dyn Fn() + Sync),
) -> Rankings {
    let boards = std::thread::scope(|scope| {
        let run = |aspect| {
            let board = fetch_board(aspect);
            step();
            board
        };
        let runs = Aspect::ALL.map(|aspect| scope.spawn(move || run(aspect)));
        runs.map(|run| run.join().ok().and_then(Result::ok))
    });
    if boards.iter().all(Option::is_some) {
        kept.read_ms = now_ms
    }
    for board in boards.into_iter().flatten() {
        kept.boards.retain(|b| b.aspect != board.aspect);
        kept.boards.push(board)
    }
    if let Ok(text) = serde_json::to_string(&kept) {
        let _ = write_whole(&format!("{dir}/rankings.json"), &text);
    }
    kept
}

/// The kept rankings, or those that come with the app.
pub fn load_rankings(dir: &str) -> Rankings {
    let kept = fs::read(format!("{dir}/rankings.json")).ok();
    let kept = kept.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    kept.unwrap_or_else(|| serde_json::from_str(include_str!("rankings.json")).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranked_models_are_those_the_user_can_run() {
        let answer = br#"{"rows":[
            {"row":{"model_name":"Claude Opus 5.6 (High)","index_score":1441.2,"leaderboard_publish_date":"2026-12-23"}},
            {"row":{"model_name":"GPT-6.3 Astra (Max)","index_score":1427.0}},
            {"row":{"model_name":"GPT-6.3 Astra (Medium)","index_score":1367.0}},
            {"row":{"model_name":"Claude Opus 5.5 (Max)","index_score":1250.0}},
            {"row":{"model_name":"GLM-5.3 (Max)","index_score":1200.0}},
            {"row":{"model_name":"GLM-5.3 (High)","index_score":null}}]}"#;
        let board = read_board(Aspect::Coding, answer).unwrap_or_default();
        assert_eq!(board.date, "2026-12-23");
        let costs = br#"{"rows":[{"row":{"model_name":"GPT-6.3 Astra (Medium)","cost_per_task_p50":0.79}}]}"#;
        let ranks = Rankings {
            boards: [board]
                .into_iter()
                .chain(read_board(Aspect::Cost, costs))
                .collect(),
            ..Default::default()
        };
        let codex = Models {
            agent: Agent::Codex,
            names: vec![ModelItem {
                id: "gpt-6.3-astra".into(),
                levels: vec!["medium".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let other = Models {
            agent: Agent::OpenCode,
            names: vec![ModelItem {
                id: "zai/glm-5.3-free".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let found = ranks.choices(Aspect::Coding, &[claude_models(), codex, other]);
        let found: Vec<_> = found
            .iter()
            .map(|m| (m.agent, m.model.as_str(), m.effort.as_str(), m.cost))
            .collect();
        assert_eq!(
            found,
            [
                (Agent::Claude, "opus", "high", None),
                (Agent::Codex, "gpt-6.3-astra", "medium", Some(0.79)),
                (Agent::OpenCode, "zai/glm-5.3-free", "", Some(0.)),
            ]
        );
        let bundled = load_rankings("");
        for aspect in Aspect::ALL {
            assert!(!bundled.choices(aspect, &[claude_models()]).is_empty())
        }
    }

    #[test]
    fn a_balanced_choice_is_new_and_worth_its_price() {
        let model = |name: &str, score, cost| RankedModel {
            agent: Agent::Claude,
            model: name.into(),
            name: name.into(),
            effort: String::new(),
            score: Some(score),
            share: 0.,
            cost,
        };
        let ranked = [
            model("Claude Fable 5.2", 1480., Some(11.09)),
            model("Claude Opus 5.5", 1450., Some(2.)),
            model("Claude Opus 5.6", 1445., Some(2.45)),
            model("GPT-6.3 Astra", 1427., Some(3.94)),
            model("GPT-6 Luna", 1118., Some(0.1)),
            model("Unknown price 2", 1440., None),
        ];
        let chosen = |policy: Policy| policy.choose(&ranked).map(|m| m.name.as_str());
        assert_eq!(chosen(Policy::Best), Some("Claude Fable 5.2"));
        assert_eq!(chosen(Policy::Balanced), Some("Claude Opus 5.6"));
        assert!(version("Claude Opus 5.10") > version("Claude Opus 5.9"));
    }
}
