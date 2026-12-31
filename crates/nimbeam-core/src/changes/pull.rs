use super::{
    GitError, Repository, Untrusted,
    git::{gh_program, git_command},
    reader_with_path,
};
use crate::{headline, text_at};
use nimbeam_git::process::{self, RunError};
use nimbeam_locale::{mark, t, tr};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

const GH_TIMEOUT: Duration = Duration::from_secs(60);
const GH_OUTPUT: usize = 4 << 20;
pub(super) const NO_GH: &str = mark!("Install the GitHub CLI (gh) to use pull requests.");
const SIGNED_OUT: &str = mark!("To sign in to GitHub, run \"gh auth login\" in a terminal.");
const ELSEWHERE: &str = mark!("The push remote of this branch is not on GitHub.");
pub(super) const UNREADABLE: &str = mark!("The answer of the GitHub CLI could not be read.");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullPhase {
    Open,
    Draft,
    Merged,
    Closed,
}

/// The result of a check, in the order the results are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CheckResult {
    Failed,
    Running,
    Passed,
    Skipped,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub result: CheckResult,
    pub link: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pull {
    pub number: u64,
    pub url: String,
    pub phase: PullPhase,
    /// Failed checks come first.
    pub checks: Vec<Check>,
}

/// The checked out branch as GitHub sees it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PullBranch {
    pub root: String,
    pub branch: String,
    pub head: String,
    pub pull: Option<Pull>,
    /// The default branch of the repository that receives the pull request.
    pub base: String,
    /// Messages of the commits that are not on the default branch, oldest first.
    pub commits: Vec<String>,
    /// The number of commits to push first, or None when the branch is pushed.
    pub push: Option<u64>,
    /// Whether the branch is pushed under its own name for the first time.
    pub publish: bool,
    /// HOST/OWNER/NAME of the repository that receives the pull request.
    pub repo: String,
    /// The pushed branch, with its owner when it is in a fork.
    pub from: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PullText {
    pub title: String,
    pub body: String,
    pub base: String,
    pub draft: bool,
}

impl PullBranch {
    /// Why no pull request can be created for the branch.
    pub fn refusal(&self) -> Option<String> {
        if let Some(pull) = &self.pull {
            Some(t!(
                "This branch has pull request #{number}.",
                number = pull.number
            ))
        } else if self.commits.is_empty() {
            Some(t!(
                "This branch has no commits that are not on {branch}.",
                branch = self.base
            ))
        } else {
            None
        }
    }
}

impl GitError {
    pub fn untrusted(&self) -> Option<&Untrusted> {
        self.untrusted.as_deref()
    }
}

/// The link when it leads to `host` over https.
pub(super) fn safe_link(host: &str, link: &str) -> Option<String> {
    let rest = link.strip_prefix("https://")?.strip_prefix(host)?;
    (!host.is_empty()
        && rest.starts_with('/')
        && link.len() <= 2048
        && !link
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\'))
    .then(|| link.into())
}

struct Remote {
    host: String,
    path: String,
    ssh: bool,
}

/// Splits a remote address into its host and OWNER/NAME.
fn parse_remote(url: &str) -> Option<Remote> {
    let (ssh, host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        let (host, path) = rest.split_once('/')?;
        let ssh = matches!(scheme, "ssh" | "git+ssh" | "ssh+git");
        if !ssh && !matches!(scheme, "https" | "http" | "git") {
            return None;
        }
        (ssh, host, path)
    } else {
        let (host, path) = url.split_once(':')?;
        (true, host, path)
    };
    let host = host.rsplit('@').next()?;
    let host = host.split(':').next()?.to_ascii_lowercase();
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    if host.is_empty() || owner.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    Some(Remote {
        host: known_host(&host).into(),
        path: path.into(),
        ssh,
    })
}

fn known_host(host: &str) -> &str {
    match host {
        "ssh.github.com" | "www.github.com" => "github.com",
        host => host,
    }
}

fn create_args(branch: &PullBranch, text: &PullText) -> Vec<String> {
    let mut args = vec![
        "pr".into(),
        "create".into(),
        format!("--repo={}", branch.repo),
        format!("--head={}", branch.from),
        format!("--base={}", text.base.trim()),
        format!("--title={}", text.title.trim().replace(['\r', '\n'], " ")),
        "--body-file=-".into(),
    ];
    if text.draft {
        args.push("--draft".into())
    }
    args
}

/// Turns the error output of gh into one short message.
fn gh_failure(code: Option<i32>, stderr: &str) -> GitError {
    if code == Some(4) || stderr.contains("HTTP 401") {
        return GitError::new(tr(SIGNED_OUT));
    }
    if stderr.contains("known GitHub host") {
        return GitError::new(tr(ELSEWHERE));
    }
    let lines: Vec<_> = stderr
        .lines()
        .map(str::trim)
        .take_while(|l| !l.starts_with("hint:"))
        .filter(|l| !l.is_empty() && !l.starts_with("Warning:"))
        .take(4)
        .collect();
    let text = plain_line(&lines.join(" "), 400);
    let text = text
        .trim_start_matches("pull request create failed: ")
        .trim_start_matches("GraphQL: ")
        .trim_end_matches(" (createPullRequest)");
    GitError::new(if text.is_empty() {
        t!("The GitHub CLI could not finish.")
    } else {
        text
    })
}

/// Text from GitHub on one line without control characters.
pub(super) fn plain_line(text: &str, most: usize) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    headline(&text, most)
}

pub(super) fn check_name(flow: &str, name: &str) -> String {
    if flow.is_empty() {
        return plain_line(name, 80);
    }
    plain_line(&format!("{flow} / {name}"), 80)
}

fn read_checks(answer: &Value, host: &str, url: &str) -> Vec<Check> {
    let mut checks: Vec<_> = answer
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let (flow, name) = (text_at(c, "workflow"), text_at(c, "name"));
            Check {
                name: check_name(flow, name),
                result: match text_at(c, "bucket") {
                    "pass" => CheckResult::Passed,
                    "skipping" => CheckResult::Skipped,
                    "fail" | "cancel" => CheckResult::Failed,
                    _ => CheckResult::Running,
                },
                // A page on another host is replaced by the list of checks on GitHub.
                link: safe_link(host, text_at(c, "link"))
                    .unwrap_or_else(|| format!("{url}/checks")),
            }
        })
        .collect();
    checks.sort_by(|a, b| (a.result, &a.name).cmp(&(b.result, &b.name)));
    checks
}

impl Repository {
    /// Runs gh in `folder`, or away from every repository when it is None.
    fn gh(
        &self,
        program: &str,
        folder: Option<&Path>,
        args: &[impl AsRef<str>],
        input: &str,
    ) -> Result<String, GitError> {
        let root = self.trust_root();
        let git = self.git().command(&root);
        let mut cmd = Command::new(program);
        cmd.env_clear();
        let mut count = 0;
        for (name, value) in git.get_envs() {
            if let Some(value) = value {
                cmd.env(name, value);
                if name == "GIT_CONFIG_COUNT" {
                    count = value.to_str().and_then(|n| n.parse().ok()).unwrap_or(0)
                }
            }
        }
        // The git started by gh gets the same protection as the git started here.
        let options: Vec<_> = git.get_args().filter_map(|a| a.to_str()).collect();
        for pair in options.windows(2).filter(|p| p[0] == "-c") {
            if let Some((key, value)) = pair[1].split_once('=') {
                cmd.env(format!("GIT_CONFIG_KEY_{count}"), key)
                    .env(format!("GIT_CONFIG_VALUE_{count}"), value);
                count += 1
            }
        }
        cmd.env("GIT_CONFIG_COUNT", count.to_string())
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_PAGER", "")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1");
        for name in [
            "GH_REPO",
            "GH_FORCE_TTY",
            "GH_DEBUG",
            "DEBUG",
            "CLICOLOR_FORCE",
        ] {
            cmd.env_remove(name);
        }
        if folder.is_none() {
            // Nothing can exist below a file, so git finds no repository.
            cmd.env("GIT_DIR", Path::new(program).join("none"));
        }
        cmd.current_dir(folder.map_or_else(env::temp_dir, Path::to_path_buf))
            .args(args.iter().map(AsRef::as_ref))
            .stderr(Stdio::piped());
        let out = if input.is_empty() {
            process::run_limited(&mut cmd, GH_TIMEOUT, GH_OUTPUT)
        } else {
            process::run(&mut cmd, input.into(), GH_TIMEOUT)
        };
        let out = out.map_err(|e| {
            GitError::new(match e {
                RunError::Spawn(_) => t!("The GitHub CLI could not be started."),
                RunError::Timeout => t!("GitHub did not answer in time."),
                RunError::TooLarge => tr(UNREADABLE),
            })
        })?;
        if !out.status.success() {
            return Err(gh_failure(
                out.status.code(),
                &String::from_utf8_lossy(&out.stderr),
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub(super) fn gh_json(
        &self,
        program: &str,
        folder: Option<&Path>,
        args: &[impl AsRef<str>],
    ) -> Result<Value, GitError> {
        serde_json::from_str(&self.gh(program, folder, args, "")?)
            .map_err(|_| GitError::new(tr(UNREADABLE)))
    }

    fn exists(&self, name: &str) -> bool {
        self.run(&["rev-parse", "-q", "--verify", name], "").is_ok()
    }

    fn count(&self, args: &[&str]) -> u64 {
        let args = [&["rev-list", "--count"], args].concat();
        self.run(&args, "")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    }

    fn remote(&self, name: &str) -> Option<Remote> {
        parse_remote(
            &self
                .run(&["remote", "get-url", "--push", name], "")
                .unwrap_or_else(|_| name.into()),
        )
    }

    fn find_pull(
        &self,
        gh: &str,
        repo: &str,
        from: (&str, &str),
        head: &str,
    ) -> Result<Option<Pull>, GitError> {
        let host = repo.split('/').next().unwrap_or_default();
        let (path, target) = from;
        let list = self.gh_json(
            gh,
            None,
            &[
                "pr",
                "list",
                &format!("--repo={repo}"),
                &format!("--head={target}"),
                "--state=all",
                "--limit=100",
                "--json=number,url,state,isDraft,headRefName,headRefOid,headRepository,headRepositoryOwner",
            ],
        )?;
        let own = |p: &&Value| {
            let owner = p
                .get("headRepositoryOwner")
                .map_or("", |o| text_at(o, "login"));
            let name = p.get("headRepository").map_or("", |r| text_at(r, "name"));
            text_at(p, "headRefName") == target
                && format!("{owner}/{name}").eq_ignore_ascii_case(path)
        };
        let mine: Vec<_> = list.as_array().into_iter().flatten().filter(own).collect();
        let open = mine.iter().find(|p| text_at(p, "state") == "OPEN");
        let Some(found) = open.or(mine.first()) else {
            return Ok(None);
        };
        let last = text_at(found, "headRefOid");
        if open.is_none()
            && last.bytes().all(|b| b.is_ascii_hexdigit())
            && self.count(&[&format!("{last}..{head}")]) > 0
        {
            return Ok(None);
        }
        let (Some(number), Some(url)) = (
            found.get("number").and_then(Value::as_u64),
            safe_link(host, text_at(found, "url")),
        ) else {
            return Err(GitError::new(tr(UNREADABLE)));
        };
        let checks = self.gh_json(
            gh,
            None,
            &[
                "pr",
                "checks",
                &number.to_string(),
                &format!("--repo={repo}"),
                "--json=name,workflow,bucket,link",
            ],
        );
        let checks = match checks {
            Err(e) if e.to_string().starts_with("no checks reported") => vec![],
            checks => read_checks(&checks?, host, &url),
        };
        Ok(Some(Pull {
            number,
            phase: match text_at(found, "state") {
                "MERGED" => PullPhase::Merged,
                "CLOSED" => PullPhase::Closed,
                _ if found.get("isDraft") == Some(&Value::Bool(true)) => PullPhase::Draft,
                _ => PullPhase::Open,
            },
            url,
            checks,
        }))
    }
}

/// The host an alias of the SSH configuration stands for.
fn ssh_host(alias: &str) -> Option<String> {
    let ssh = crate::locate("ssh").filter(|p| Path::new(p).is_absolute())?;
    let mut cmd = Command::new(ssh);
    cmd.args(["-G", "--", alias]).stderr(Stdio::null());
    let out = process::run_limited(&mut cmd, Duration::from_secs(5), GH_OUTPUT).ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let host = text.lines().find_map(|l| l.strip_prefix("hostname "))?;
    Some(known_host(&host.trim().to_ascii_lowercase()).into())
}

/// Looks up the pull request of the checked out branch and what a new one would hold.
pub fn look_up_pull(folder: &str, path: Option<&str>) -> Result<PullBranch, GitError> {
    if crate::is_remote(folder) {
        return crate::remote::pull(folder);
    }
    let mut repo = reader_with_path(folder, path)?;
    repo.cwd = repo
        .run(&["rev-parse", "--show-toplevel"], "")
        .map_err(|_| GitError::new(t!("This folder is not a Git repository.")))?;
    let gh = gh_program(path).ok_or_else(|| GitError::new(tr(NO_GH)))?;
    let root = Path::new(&repo.cwd);
    let git = repo.git();
    let branch = git
        .current_branch(root)
        .ok_or_else(|| GitError::new(t!("Check out a branch first.")))?;
    let head = repo.run(&["rev-parse", "-q", "--verify", "HEAD"], "")?;
    let mut publish = git.branch_destination(root, &branch, false).is_err();
    let place = |publish| {
        git.branch_destination(root, &branch, publish)
            .map_err(GitError::new)
    };
    let (mut remote, mut target) = place(publish)?;

    let base = repo.gh_json(
        &gh,
        Some(root),
        &["repo", "view", "--json=url,defaultBranchRef"],
    )?;
    let default = base
        .get("defaultBranchRef")
        .map_or("", |r| text_at(r, "name"))
        .to_owned();
    let base = text_at(&base, "url")
        .strip_prefix("https://")
        .ok_or_else(|| GitError::new(tr(UNREADABLE)))?
        .to_owned();
    let (host, base_path) = base
        .split_once('/')
        .ok_or_else(|| GitError::new(tr(UNREADABLE)))?;
    // A branch that only follows the default branch is pushed under its own name.
    if target == format!("refs/heads/{default}") && branch != default {
        publish = true;
        (remote, target) = place(true)?;
    }
    let target = target.strip_prefix("refs/heads/").unwrap_or(&target);
    let mut own = repo
        .remote(&remote)
        .ok_or_else(|| GitError::new(tr(ELSEWHERE)))?;
    if own.host != host && !(own.ssh && ssh_host(&own.host).as_deref() == Some(host)) {
        return Err(GitError::new(tr(ELSEWHERE)));
    }
    if !own.path.eq_ignore_ascii_case(base_path) {
        let full = format!("{host}/{}", own.path);
        let fork = repo.gh_json(&gh, None, &["repo", "view", "--json=url", "--", &full])?;
        own.path = text_at(&fork, "url")
            .strip_prefix(&format!("https://{host}/"))
            .ok_or_else(|| GitError::new(tr(UNREADABLE)))?
            .into()
    }
    let from = match own.path.split_once('/') {
        Some((owner, _)) if !own.path.eq_ignore_ascii_case(base_path) => {
            format!("{owner}:{target}")
        }
        _ => target.to_owned(),
    };
    let pull = repo.find_pull(&gh, &base, (&own.path, target), &head)?;

    let mut commits = vec![];
    if target != default {
        let names = git.remotes(root).map_err(GitError::new)?;
        let source = names
            .iter()
            .find(|n| {
                repo.remote(n)
                    .is_some_and(|r| r.path.eq_ignore_ascii_case(base_path))
            })
            .unwrap_or(&remote);
        let known = [
            format!("refs/remotes/{source}/{default}"),
            format!("refs/heads/{default}"),
        ];
        // Without a copy of the default branch only the last commit is known to be new.
        let (range, most) = match known.iter().find(|r| repo.exists(r)) {
            Some(r) => (format!("{r}..{head}"), "--max-count=100"),
            None => (head.clone(), "--max-count=1"),
        };
        let log = repo.run(
            &[
                "log",
                "-z",
                "--reverse",
                "--format=%s%n%b",
                most,
                &range,
                "--",
            ],
            "",
        )?;
        commits.extend(
            log.split('\0')
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(String::from),
        )
    }
    let pushed = format!("refs/remotes/{remote}/{target}");
    let push = if repo.exists(&pushed) {
        Some(repo.count(&[&format!("{pushed}..{head}")])).filter(|&n| n > 0)
    } else {
        Some(repo.count(&[&head, "--not", "--remotes"]))
    };
    Ok(PullBranch {
        branch,
        head,
        pull,
        base: default,
        commits,
        push,
        publish,
        from,
        repo: base,
        root: repo.cwd,
    })
}

/// Pushes the branch when that is needed and creates the pull request.
pub fn create_pull(
    branch: &PullBranch,
    text: &PullText,
    path: Option<&str>,
) -> Result<(), GitError> {
    if crate::is_remote(&branch.root) {
        return crate::remote::call::create_pull(branch, text);
    }
    let repo = git_command(&branch.root, path)?;
    let gh = gh_program(path).ok_or_else(|| GitError::new(tr(NO_GH)))?;
    repo.check_head(&branch.head, &branch.branch)?;
    if branch.push.is_some() {
        repo.require_trust()?;
        repo.git()
            .push_branch(Path::new(&branch.root), &branch.branch, branch.publish)
            .map_err(GitError::new)?;
        repo.check_head(&branch.head, &branch.branch)?
    }
    repo.gh(&gh, None, &create_args(branch, text), &text.body)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_with_a_leading_dash_stays_one_argument() {
        let branch = PullBranch {
            repo: "github.com/own/repo".into(),
            from: "fork:feature".into(),
            ..PullBranch::default()
        };
        let text = PullText {
            title: "--web\n--repo=evil/repo".into(),
            base: "main".into(),
            ..PullText::default()
        };
        assert_eq!(
            create_args(&branch, &text),
            [
                "pr",
                "create",
                "--repo=github.com/own/repo",
                "--head=fork:feature",
                "--base=main",
                "--title=--web --repo=evil/repo",
                "--body-file=-",
            ]
        )
    }

    #[test]
    fn links_to_other_hosts_are_refused() {
        let safe = |link| safe_link("github.com", link).is_some();
        assert!(safe("https://github.com/own/repo/pull/1"));
        for link in [
            "http://github.com/own/repo",
            "https://github.com.evil.dev/own",
            "https://github.com@evil.dev/own",
            "https://evil.dev/github.com/",
            "https://github.com/own repo",
            "file:///etc/passwd",
        ] {
            assert!(!safe(link), "{link}")
        }
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_pushed_or_created_after_the_branch_moved() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = env::temp_dir().join(format!("nimbeam-pull-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let at = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        fs::create_dir_all(at("bin")).unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .args(["-c", "user.name=a", "-c", "user.email=a@b.c", "-C"])
                .arg(&dir)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q", "--bare", "remote"]);
        git(&["init", "-q", "-b", "feature", "work"]);
        let work = at("work");
        let remote = at("remote");
        git(&["-C", &work, "remote", "add", "origin", &remote]);
        let commit = || {
            let args = ["-C", &work, "commit", "-q", "--allow-empty", "-m", "x"];
            git(&args);
            git(&["-C", &work, "rev-parse", "HEAD"])
        };
        let gh = at("bin/gh");
        let calls = at("calls");
        fs::write(
            &gh,
            format!("#!/bin/sh\necho \"$@\" >> '{calls}'\ncat >> '{calls}'\n"),
        )
        .unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", at("bin"), env::var("PATH").unwrap());
        let mut branch = PullBranch {
            head: commit(),
            root: work.clone(),
            branch: "feature".into(),
            push: Some(1),
            publish: true,
            ..PullBranch::default()
        };
        let text = PullText {
            title: "Title".into(),
            body: "Body".into(),
            ..PullText::default()
        };
        let moved = commit();
        assert!(create_pull(&branch, &text, Some(&path)).is_err());
        assert!(!Path::new(&calls).exists());
        assert_eq!(git(&["-C", &remote, "for-each-ref"]), "");
        branch.head = moved.clone();
        create_pull(&branch, &text, Some(&path)).unwrap();
        assert!(git(&["-C", &remote, "for-each-ref"]).starts_with(&moved));
        assert!(
            fs::read_to_string(&calls)
                .unwrap()
                .ends_with("--body-file=-\nBody")
        );
        fs::remove_dir_all(&dir).unwrap()
    }
}
