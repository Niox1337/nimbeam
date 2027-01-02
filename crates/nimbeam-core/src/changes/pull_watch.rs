use super::{GitError, git::gh_program, pull::*, reader_with_path};
use crate::{EntryKind, Thread, text_at};
use nimbeam_locale::tr;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MOST: usize = 50;
const TEXT: usize = 2000;
const QUESTION: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){state headRefOid commits(last:1){nodes{commit{statusCheckRollup{contexts(last:100){nodes{... on CheckRun{name conclusion detailsUrl startedAt checkSuite{workflowRun{event workflow{name}}}} ... on StatusContext{context state targetUrl}}}}}}} reviews(last:50){nodes{author{login} viewerDidAuthor body url submittedAt comments(first:100){nodes{body path line url}}}} comments(last:100){nodes{author{__typename login} viewerDidAuthor body url createdAt}}}}}";

/// An open pull request of a thread and what the user has not dealt with yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PullWatch {
    /// HOST/OWNER/NAME
    pub repo: String,
    pub number: u64,
    /// When the newest known comment was written.
    pub seen: String,
    /// The commit with the failed checks in `told`.
    pub head: String,
    pub told: Vec<String>,
    pub checks: Vec<PullCheck>,
    pub comments: Vec<PullComment>,
    /// How often failed checks went back to the agent by themselves.
    pub handed: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PullCheck {
    pub name: String,
    pub link: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PullComment {
    pub author: String,
    /// The file and line it is about, if any.
    pub place: String,
    pub text: String,
    pub link: String,
    pub written: String,
}

/// What GitHub tells about a watched pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PullReport {
    pub open: bool,
    pub head: String,
    pub running: bool,
    /// The failed checks of the last commit.
    pub failed: Vec<PullCheck>,
    /// The comments of others.
    pub comments: Vec<PullComment>,
}

impl PullWatch {
    pub fn is_quiet(&self) -> bool {
        self.checks.is_empty() && self.comments.is_empty()
    }

    pub fn is_same(&self, repo: &str, number: u64) -> bool {
        self.repo == repo && self.number == number
    }

    /// Takes over what another watch of the same pull request still has to tell.
    pub fn join(&mut self, mut other: Self) {
        let known = |c: &PullComment| self.comments.iter().any(|own| own.link == c.link);
        other.comments.retain(|c| !known(c));
        self.comments.splice(..0, other.comments);
        if self.head.is_empty() {
            (self.head, self.told, self.checks) = (other.head, other.told, other.checks)
        }
    }

    /// Takes in a report. Returns whether checks failed and whether comments came that were not
    /// told before.
    pub fn hear(&mut self, report: PullReport) -> (bool, bool) {
        if self.head != report.head {
            self.head = report.head;
            self.told.clear();
            self.checks.clear()
        }
        let is_new = |c: &PullCheck| !self.told.contains(&c.name);
        let is_open = |c: &PullCheck| self.checks.iter().any(|open| open.name == c.name);
        let failed = report.failed.iter().any(is_new);
        let told = report.failed.iter().map(|c| c.name.clone()).collect();
        let mut checks = report.failed;
        checks.retain(|c| is_new(c) || is_open(c));
        (self.told, self.checks) = (told, checks);
        let mut new = report.comments;
        new.retain(|c| c.written > self.seen);
        let commented = !new.is_empty();
        if let Some(last) = new.iter().map(|c| &c.written).max() {
            self.seen.clone_from(last)
        }
        self.comments.extend(new);
        let extra = self.comments.len().saturating_sub(MOST);
        self.comments.drain(..extra);
        (failed, commented)
    }

    /// The request that hands the news to an agent.
    pub fn request(&self) -> String {
        let mut text = String::new();
        if !self.checks.is_empty() {
            text += &format!("Fix the failed checks of pull request #{}:\n", self.number);
            for c in &self.checks {
                text += &format!("- {} {}\n", c.name, c.link)
            }
        }
        if !self.comments.is_empty() {
            let new = "Check and address these comments on pull request";
            text += &format!("{new} #{}:\n", self.number);
            for c in &self.comments {
                let place = Some(&c.place).filter(|p| !p.is_empty());
                let place = place.map_or(String::new(), |p| format!(" {p}"));
                let body = c.text.replace('\n', "\n  ");
                text += &format!("- {}{place}: {body}\n  {}\n", c.author, c.link)
            }
        }
        text.trim_end().into()
    }
}

impl Thread {
    /// Whether the last turn mentions a pull request that is not watched here.
    pub fn names_new_pull(&self) -> bool {
        let known = self.pull.as_ref();
        let known = known.map(|w| format!("{}/pull/{}", w.repo, w.number));
        let turn = self.entries.iter().rev();
        let mut turn = turn.take_while(|e| e.kind != EntryKind::Prompt || e.child);
        turn.any(|e| {
            !known.as_ref().is_some_and(|known| e.text.contains(known))
                && (e.text.contains("/pull/") || e.text.contains("gh pr create"))
        })
    }
}

fn plain(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let shown = text.trim().chars();
    let shown = shown.filter(|c| *c == '\n' || !c.is_control());
    shown.take(TEXT).collect()
}

fn read_report(answer: &Value, host: &str) -> Option<PullReport> {
    let pull = &answer["data"]["repository"]["pullRequest"];
    let list = |v: &Value| v["nodes"].as_array().cloned().unwrap_or_default();
    let link = |v: &Value, name| safe_link(host, text_at(v, name)).unwrap_or_default();
    let roll = &pull["commits"]["nodes"][0]["commit"]["statusCheckRollup"];
    // A check that ran again is listed with each of its runs. The last one counts.
    let mut runs = list(&roll["contexts"]);
    runs.retain(|c| !matches!(text_at(c, "conclusion"), "SKIPPED" | "NEUTRAL"));
    runs.sort_by(|a, b| text_at(a, "startedAt").cmp(text_at(b, "startedAt")));
    let name = |c: &Value| {
        let name = if c.get("context").is_some() {
            "context"
        } else {
            "name"
        };
        text_at(c, name).to_owned()
    };
    let kind = |c: &Value| {
        (
            name(c),
            c["checkSuite"]["workflowRun"]["event"].clone(),
            c["checkSuite"]["workflowRun"]["workflow"]["name"].clone(),
        )
    };
    let last = |(i, c): &(usize, &Value)| !runs[i + 1..].iter().any(|later| kind(later) == kind(c));
    let failed = runs.iter().enumerate().filter(last).filter_map(|(_, c)| {
        let (state, url) = if c.get("context").is_some() {
            ("state", "targetUrl")
        } else {
            ("conclusion", "detailsUrl")
        };
        let bad = [
            "FAILURE",
            "ERROR",
            "TIMED_OUT",
            "CANCELLED",
            "STARTUP_FAILURE",
            "ACTION_REQUIRED",
        ];
        bad.contains(&text_at(c, state)).then(|| PullCheck {
            name: {
                let run = &c["checkSuite"]["workflowRun"];
                let event = Some(text_at(run, "event")).filter(|event| !event.is_empty());
                let event = event.map_or(String::new(), |event| format!(" ({event})"));
                let name = format!("{}{event}", name(c));
                check_name(text_at(&run["workflow"], "name"), &name)
            },
            link: link(c, url),
        })
    });
    let mut failed: Vec<PullCheck> = failed.collect();
    failed.sort_by(|a, b| a.name.cmp(&b.name));
    failed.dedup_by(|a, b| a.name == b.name);
    let running = |c: &Value| {
        let state = [text_at(c, "conclusion"), text_at(c, "state")].concat();
        matches!(&*state, "" | "PENDING" | "EXPECTED")
    };
    let mut comments = Vec::new();
    let mut add = |by: &Value, on: &Value, written: &str| {
        let text = plain(text_at(on, "body"));
        if text.is_empty() {
            return;
        }
        let place = match (text_at(on, "path"), on["line"].as_u64()) {
            ("", _) => String::new(),
            (path, Some(line)) => format!("{}:{line}", plain_line(path, 400)),
            (path, None) => plain_line(path, 400),
        };
        comments.push(PullComment {
            author: plain_line(text_at(&by["author"], "login"), 80),
            place,
            text,
            link: link(on, "url"),
            written: written.into(),
        })
    };
    let own = |v: &Value| v["viewerDidAuthor"] == true;
    for review in list(&pull["reviews"]).iter().filter(|r| !own(r)) {
        let written = text_at(review, "submittedAt");
        add(review, review, written);
        for c in list(&review["comments"]) {
            add(review, &c, written)
        }
    }
    let by_program = |c: &Value| text_at(&c["author"], "__typename") == "Bot";
    for c in list(&pull["comments"]) {
        if !own(&c) && !by_program(&c) {
            add(&c, &c, text_at(&c, "createdAt"))
        }
    }
    Some(PullReport {
        open: match text_at(pull, "state") {
            "" => return None,
            state => state == "OPEN",
        },
        head: text_at(pull, "headRefOid").into(),
        running: runs.iter().any(running),
        failed,
        comments,
    })
}

/// Asks GitHub about a watched pull request, on the host of the folder if it is on one.
pub fn read_pull(
    folder: &str,
    repo: &str,
    number: u64,
    path: Option<&str>,
) -> Result<PullReport, GitError> {
    if crate::is_remote(folder) {
        return crate::remote::call::read_pull(folder, repo, number);
    }
    let unreadable = || GitError::new(tr(UNREADABLE));
    let (host, rest) = repo.split_once('/').ok_or_else(unreadable)?;
    let (owner, name) = rest.split_once('/').ok_or_else(unreadable)?;
    let gh = gh_program(path).ok_or_else(|| GitError::new(tr(NO_GH)))?;
    let answer = reader_with_path(folder, path)?.gh_json(
        &gh,
        None,
        &[
            "api",
            "graphql",
            &format!("--hostname={host}"),
            &format!("--raw-field=owner={owner}"),
            &format!("--raw-field=name={name}"),
            &format!("--field=number={number}"),
            &format!("--raw-field=query={QUESTION}"),
        ],
    )?;
    read_report(&answer, host).ok_or_else(unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn failed_checks_and_comments_of_others_are_told_once() {
        let answer = |head: &str, tests: &str, docs: &str| {
            let checks = json!([
                {"name": "Tests", "conclusion": tests, "detailsUrl": "https://github.com/a/b/runs/1"},
                {"context": "Docs", "state": docs, "targetUrl": ""},
                {"name": "Lint", "conclusion": "SUCCESS", "startedAt": "2026-01-02", "detailsUrl": ""},
                {"name": "Lint", "conclusion": "FAILURE", "startedAt": "2026-01-01", "detailsUrl": ""}
            ]);
            let review = json!({"author": {"login": "ann"}, "viewerDidAuthor": false, "body": "", "url": "",
                "submittedAt": "2026-01-02T00:00:00Z", "comments": {"nodes": [
                    {"body": "Wrong\u{1b}[31m sign", "path": "a.rs", "line": 3, "url": "https://evil.example/x"}]}});
            let comment = |kind: &str, own: bool| {
                json!({"author": {"__typename": kind, "login": "x"},
                "viewerDidAuthor": own, "body": "Hi", "url": "", "createdAt": "2026-01-03T00:00:00Z"})
            };
            json!({"data": {"repository": {"pullRequest": {"state": "OPEN", "headRefOid": head,
                "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": checks}}}}]},
                "reviews": {"nodes": [review]},
                "comments": {"nodes": [comment("Bot", false), comment("User", true)]}}}}})
        };
        let read =
            |head, tests, docs| read_report(&answer(head, tests, docs), "github.com").unwrap();
        let mut watch = PullWatch {
            number: 7,
            seen: "2026-01-01T00:00:00Z".into(),
            ..PullWatch::default()
        };
        assert_eq!(watch.hear(read("one", "FAILURE", "PENDING")), (true, true));
        assert_eq!(
            watch.request(),
            "Fix the failed checks of pull request #7:\n- Tests https://github.com/a/b/runs/1\nCheck and address these comments on pull request #7:\n- ann a.rs:3: Wrong[31m sign"
        );
        let quiet = (false, false);
        assert_eq!(watch.hear(read("one", "FAILURE", "PENDING")), quiet);
        assert_eq!(watch.hear(read("one", "FAILURE", "ERROR")), (true, false));
        assert_eq!(watch.checks.len(), 2);
        let again = read("one", "", "ERROR");
        assert!(again.running);
        assert_eq!(watch.hear(again), quiet);
        assert_eq!(watch.hear(read("one", "FAILURE", "ERROR")), (true, false));
        assert_eq!(watch.hear(read("two", "SUCCESS", "SUCCESS")), quiet);
        assert!(watch.checks.is_empty() && watch.comments.len() == 1);
        assert_eq!(watch.hear(read("two", "FAILURE", "SUCCESS")), (true, false));
        assert!(read_report(&json!({"data": null}), "github.com").is_none());
    }
}
