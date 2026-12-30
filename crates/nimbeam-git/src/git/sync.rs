//! 推送分支：算出分支推送到哪个远程的哪个引用。

use super::*;

impl Git {
    /// 推送本地分支 `branch`（不必是当前分支）。
    pub fn push_branch(&self, root: &Path, branch: &str, publish: bool) -> Result<(), String> {
        let (remote, target) = self.branch_destination(root, branch, publish)?;
        self.push_to(root, branch, (&remote, &target), publish)
    }

    /// 推送本地分支 `branch` 到指定的（远程，完整的目标引用）。
    pub fn push_to(
        &self,
        root: &Path,
        branch: &str,
        (remote, target): (&str, &str),
        publish: bool,
    ) -> Result<(), String> {
        let source = format!("refs/heads/{branch}");
        if remote.starts_with('-') || target.starts_with('-') {
            return Err(t!("This repository has no remote configured").to_owned());
        }
        let destination = match target.starts_with("refs/") {
            true => target.to_owned(),
            false => format!("refs/heads/{target}"),
        };
        let spec = format!("{source}:{destination}");
        let mut args = vec!["push"];
        if publish && target == source {
            args.push("--set-upstream");
        }
        args.extend(["--end-of-options", remote, &spec]);
        self.operate(root, &args)
    }

    /// 推送本地分支 `branch` 时的（远程，完整的目标引用）。
    pub fn branch_destination(
        &self,
        root: &Path,
        branch: &str,
        publish: bool,
    ) -> Result<(String, String), String> {
        if branch.starts_with('-') {
            return Err(t!("This repository has no remote configured").to_owned());
        }
        if publish {
            let remote = self.publish_target(root, branch)?;
            let target = self.configured_push(root, &remote, branch);
            let target = target.unwrap_or_else(|| format!("refs/heads/{branch}"));
            return Ok((remote, target));
        }
        let config = self.sync_config(root);
        SyncConfig::parse(&config, branch)
            .branch_target(branch)
            .ok_or_else(|| t!("\"{branch}\" has no upstream branch", branch))
    }

    fn head_ref(&self, root: &Path) -> Result<String, String> {
        let mut command = self.command(root);
        command.args(["symbolic-ref", "--quiet", "HEAD"]);
        let branch = self.run(&mut command, STATUS_TIMEOUT)?;
        Ok(String::from_utf8_lossy(&branch)
            .trim_end_matches(['\n', '\r'])
            .to_owned())
    }

    /// 返回当前分支的名字；分离头指针时为 `None`。
    pub fn current_branch(&self, root: &Path) -> Option<String> {
        self.head_ref(root)
            .ok()?
            .strip_prefix("refs/heads/")
            .map(str::to_owned)
    }

    fn sync_config(&self, root: &Path) -> String {
        let pattern = concat!(
            r"^(push\.default|remote\.(pushdefault|.*\.push)",
            r"|branch\..*\.(remote|merge|pushremote))$"
        );
        let mut command = self.command(root);
        command.args(["config", "-z", "--get-regexp", pattern]);
        let stdout = self.run(&mut command, STATUS_TIMEOUT).unwrap_or_default();
        String::from_utf8_lossy(&stdout).into_owned()
    }

    fn configured_push(&self, root: &Path, remote: &str, branch: &str) -> Option<String> {
        let mut command = self.command(root);
        command.args(["config", "--get-all", &format!("remote.{remote}.push")]);
        let stdout = self.run(&mut command, STATUS_TIMEOUT).ok()?;
        refspec_target(String::from_utf8_lossy(&stdout).lines(), branch)
    }

    /// 返回发布分支 `branch` 时使用的远程。
    fn publish_target(&self, root: &Path, branch: &str) -> Result<String, String> {
        let remotes = self.remotes(root)?;
        let mut usable = remotes.iter().filter(|r| !r.starts_with('-'));
        let first = usable
            .next()
            .ok_or_else(|| t!("This repository has no remote configured").to_owned())?;
        if usable.next().is_none() {
            return Ok(first.clone());
        }
        let config = self.sync_config(root);
        SyncConfig::parse(&config, branch)
            .publish_remote(&remotes)
            .ok_or_else(|| t!("This repository has no remote configured").to_owned())
    }
}

struct SyncConfig<'a> {
    remote: Option<&'a str>,
    merge: Option<&'a str>,
    push_remote: Option<&'a str>,
    push_default: Option<&'a str>,
    mode: Option<&'a str>,
    specs: Vec<(&'a str, &'a str)>,
}

impl<'a> SyncConfig<'a> {
    fn parse(config: &'a str, branch: &str) -> Self {
        let prefix = format!("branch.{branch}.");
        let (mut remote, mut merge, mut push_remote, mut push_default) = (None, None, None, None);
        let (mut mode, mut specs) = (None, Vec::new());
        for (name, value) in config.split('\0').filter_map(|e| e.split_once('\n')) {
            match name {
                "push.default" => mode = Some(value),
                "remote.pushdefault" => push_default = Some(value),
                _ if name.starts_with(&prefix) => match &name[prefix.len()..] {
                    "pushremote" => push_remote = Some(value),
                    "remote" => remote = Some(value),
                    "merge" => merge = Some(value),
                    _ => {}
                },
                _ => {
                    let pushed = name
                        .strip_prefix("remote.")
                        .and_then(|n| n.strip_suffix(".push"));
                    specs.extend(pushed.map(|remote| (remote, value)));
                }
            }
        }
        Self {
            remote,
            merge,
            push_remote,
            push_default,
            mode,
            specs,
        }
    }

    fn publish_remote(&self, remotes: &[String]) -> Option<String> {
        let mut usable = remotes.iter().filter(|name| !name.starts_with('-'));
        [
            self.push_remote,
            self.push_default,
            self.remote,
            Some("origin"),
        ]
        .into_iter()
        .flatten()
        .find_map(|name| usable.clone().find(|r| r.as_str() == name))
        .or_else(|| usable.next())
        .cloned()
    }

    fn branch_target(&self, branch: &str) -> Option<(String, String)> {
        let remote = self.remote?;
        let pushes_to = self.push_remote.or(self.push_default).unwrap_or(remote);
        if pushes_to.starts_with('-') {
            return None;
        }
        let same = || format!("refs/heads/{branch}");
        let target = match (self.configured(pushes_to, branch), self.mode) {
            (Some(target), _) => target,
            _ if pushes_to != remote => same(),
            (None, Some("current" | "matching")) => same(),
            (None, Some("nothing")) => return None,
            (None, _) => self.merge?.to_owned(),
        };
        Some((pushes_to.to_owned(), target))
    }

    fn configured(&self, remote: &str, branch: &str) -> Option<String> {
        let own = self.specs.iter().filter(|(r, _)| *r == remote);
        refspec_target(own.map(|(_, spec)| *spec), branch)
    }
}

fn refspec_target<'a>(specs: impl IntoIterator<Item = &'a str>, branch: &str) -> Option<String> {
    let full = format!("refs/heads/{branch}");
    specs.into_iter().find_map(|spec| {
        let spec = spec.trim_ascii();
        let (src, dst) = spec.strip_prefix('+').unwrap_or(spec).split_once(':')?;
        if src.is_empty() || src.starts_with('^') || dst.is_empty() {
            return None;
        }
        match (src.split_once('*'), dst.split_once('*')) {
            (Some((head, tail)), Some((before, after))) => {
                let name = full.strip_prefix(head)?.strip_suffix(tail)?;
                Some(format!("{before}{name}{after}"))
            }
            (None, None) => ["HEAD", "@", branch, &full]
                .contains(&src)
                .then(|| dst.to_owned()),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests;
