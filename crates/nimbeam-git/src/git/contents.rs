//! 一次读取多个文件版本在仓库中保存的内容：一个提交改动的全部文件，各自在父提交和该提交中的
//! 版本。

use super::*;

/// 一批读取的内容合计的上限（16 MiB，取自调参）。
const BATCH_BYTES: u64 = 16 << 20;

/// 批量读取到的一个文件版本（见 [`Git::contents_at`]）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum VersionContent {
    #[default]
    Absent,
    TooLarge(u64),
    Bytes(Vec<u8>),
}

/// 子模块在父仓库的 `HEAD`、暂存区和工作区中的提交号；对应版本中没有该子模块时为 `None`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubmoduleCommits {
    pub head: Option<String>,
    pub index: Option<String>,
    pub worktree: Option<String>,
}

fn gitlink_record(record: &[u8]) -> Option<(Option<&[u8]>, String)> {
    let meta = record.split(|b| *b == b'\t').next()?;
    let mut fields = meta.split(|b| *b == b' ');
    if fields.next()? != b"160000" {
        return None;
    }
    let second = fields.next()?;
    let third = fields.next()?;
    let (oid, stage) = if second == b"commit" {
        (third, None)
    } else {
        (second, Some(third))
    };
    let oid = std::str::from_utf8(oid).ok()?;
    is_commit_hash(oid).then(|| (stage, oid.to_owned()))
}

impl Git {
    /// 读取子模块 `path` 在父仓库 `HEAD`、暂存区和工作区中的提交号。
    pub fn submodule_commits(
        &self,
        root: &Path,
        path: &Path,
        cancel: &Cancel,
    ) -> Result<SubmoduleCommits, String> {
        let relative = slash_path(root, path)?;
        let head = if self.born(root, cancel) {
            let args = ["--literal-pathspecs", "ls-tree", "-z", "HEAD", "--"];
            self.gitlink(root, &args, &relative, cancel)?
        } else {
            None
        };
        let args = ["--literal-pathspecs", "ls-files", "--stage", "-z", "--"];
        let index = self.gitlink(root, &args, &relative, cancel)?;
        let worktree = self.submodule_head(path, cancel)?;
        Ok(SubmoduleCommits {
            head,
            index,
            worktree,
        })
    }

    /// 返回子模块 `path` 在版本 `rev` 中记录的提交号，该版本中没有这个子模块时为 `None`。
    pub fn submodule_at(
        &self,
        root: &Path,
        rev: &str,
        path: &Path,
        cancel: &Cancel,
    ) -> Result<Option<String>, String> {
        let args = ["--literal-pathspecs", "ls-tree", "-z", rev, "--"];
        self.gitlink(root, &args, &slash_path(root, path)?, cancel)
    }

    fn gitlink(
        &self,
        root: &Path,
        args: &[&str],
        relative: &OsStr,
        cancel: &Cancel,
    ) -> Result<Option<String>, String> {
        let mut command = self.command(root);
        command.args(args).arg(relative);
        let stdout = self.run(&mut command, SHOW_TIMEOUT, cancel)?;
        let mut fallback = None;
        for record in stdout
            .split(|b| *b == 0)
            .filter(|record| !record.is_empty())
        {
            if let Some((stage, oid)) = gitlink_record(record) {
                if matches!(stage, None | Some(b"0") | Some(b"2")) {
                    return Ok(Some(oid));
                }
                fallback.get_or_insert(oid);
            }
        }
        Ok(fallback)
    }

    fn submodule_head(&self, path: &Path, cancel: &Cancel) -> Result<Option<String>, String> {
        if git_dir(path).is_none() {
            return Ok(None);
        }
        let mut command = self.command(path);
        command.args(["rev-parse", "--verify", "--quiet", "HEAD"]);
        let output = process::run(&mut command, Vec::new(), SHOW_TIMEOUT, cancel)
            .map_err(|e| describe(&e))?;
        if !output.status.success() {
            return Ok(None);
        }
        let oid = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Ok((!oid.is_empty()).then_some(oid))
    }

    /// 一次读取多个文件版本在仓库中保存的内容：`wanted` 的每一项是（版本，文件），结果按相同的顺序。
    pub fn contents_at(
        &self,
        root: &Path,
        wanted: &[(&str, &Path)],
        limit: u64,
        cancel: &Cancel,
    ) -> Result<Vec<VersionContent>, String> {
        let mut found: Vec<Option<VersionContent>> = vec![None; wanted.len()];
        let mut lines: Vec<(usize, Vec<u8>)> = Vec::new();
        for (i, &(rev, path)) in wanted.iter().enumerate() {
            let relative = slash_path(root, path)?;
            let spec = spec_bytes(&joined_arg(&[OsStr::new(rev), OsStr::new(":"), &relative]));
            if spec.contains(&b'\n') || spec.contains(&b'\r') {
                found[i] = Some(self.stored_content(root, spec, limit, cancel)?);
            } else {
                lines.push((i, spec));
            }
        }
        if lines.is_empty() {
            return Ok(found.into_iter().map(Option::unwrap_or_default).collect());
        }

        let input = |items: &[&(usize, Vec<u8>)]| {
            let mut bytes = Vec::new();
            for (_, spec) in items {
                bytes.extend_from_slice(spec);
                bytes.push(b'\n');
            }
            bytes
        };
        let all: Vec<&(usize, Vec<u8>)> = lines.iter().collect();
        let checked = self.cat_file(root, &["--batch-check"], input(&all), SHOW_TIMEOUT, cancel)?;
        let sizes = parse_batch_check(&checked, lines.len())?;

        let mut batches: Vec<Vec<&(usize, Vec<u8>)>> = Vec::new();
        let mut total = 0;
        for (line, size) in lines.iter().zip(sizes) {
            match size {
                None => found[line.0] = Some(VersionContent::Absent),
                Some(size) if size > limit => found[line.0] = Some(VersionContent::TooLarge(size)),
                Some(size) => {
                    if batches.is_empty() || total + size > BATCH_BYTES {
                        batches.push(Vec::new());
                        total = 0;
                    }
                    total += size;
                    if let Some(batch) = batches.last_mut() {
                        batch.push(line);
                    }
                }
            }
        }
        for batch in batches {
            let out = self.cat_file(root, &["--batch"], input(&batch), SHOW_TIMEOUT, cancel)?;
            for (line, content) in batch.iter().zip(parse_batch(&out, batch.len())?) {
                found[line.0] = Some(content);
            }
        }
        Ok(found.into_iter().map(Option::unwrap_or_default).collect())
    }

    fn stored_content(
        &self,
        root: &Path,
        spec: Vec<u8>,
        limit: u64,
        cancel: &Cancel,
    ) -> Result<VersionContent, String> {
        #[cfg(unix)]
        let spec: OsString = std::os::unix::ffi::OsStringExt::from_vec(spec);
        #[cfg(not(unix))]
        let spec = OsString::from(String::from_utf8_lossy(&spec).into_owned());
        let run = |args: &[&str]| {
            let mut command = self.command(root);
            command
                .arg("cat-file")
                .args(args)
                .arg("--end-of-options")
                .arg(&spec);
            command.env("LC_ALL", "C").stderr(Stdio::piped());
            match process::run(&mut command, Vec::new(), SHOW_TIMEOUT, cancel) {
                Ok(output) if output.status.success() => Ok(Some(output.stdout)),
                Ok(output) if output.status.code() == Some(128) => Ok(None),
                Ok(output) => Err(failure(&output.stderr)),
                Err(e) => Err(describe(&e)),
            }
        };
        let Some(size) = run(&["-s"])? else {
            return Ok(VersionContent::Absent);
        };
        let size: u64 =
            (String::from_utf8_lossy(&size).trim().parse()).map_err(|_| "Git failed".to_owned())?;
        if size > limit {
            return Ok(VersionContent::TooLarge(size));
        }
        Ok(run(&["blob"])?.map_or(VersionContent::Absent, VersionContent::Bytes))
    }

    fn cat_file(
        &self,
        root: &Path,
        args: &[&str],
        input: Vec<u8>,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<Vec<u8>, String> {
        let mut command = self.command(root);
        command
            .arg("cat-file")
            .args(args)
            .env("LC_ALL", "C")
            .stderr(Stdio::piped());
        match process::run(&mut command, input, timeout, cancel) {
            Ok(output) if output.status.success() => Ok(output.stdout),
            Ok(output) => Err(failure(&output.stderr)),
            Err(e) => Err(describe(&e)),
        }
    }
}

fn spec_bytes(spec: &OsStr) -> Vec<u8> {
    #[cfg(unix)]
    return std::os::unix::ffi::OsStrExt::as_bytes(spec).to_vec();
    #[cfg(not(unix))]
    spec.to_string_lossy().as_bytes().to_vec()
}

pub(super) fn parse_batch_check(output: &[u8], count: usize) -> Result<Vec<Option<u64>>, String> {
    let text = String::from_utf8_lossy(output);
    let sizes: Vec<Option<u64>> = (text.lines())
        .take(count)
        .map(|line| {
            let mut fields = line.rsplitn(3, ' ');
            let (size, kind) = (fields.next()?, fields.next()?);
            (kind == "blob").then(|| size.parse().ok()).flatten()
        })
        .collect();
    if sizes.len() == count {
        Ok(sizes)
    } else {
        Err("Git failed".to_owned())
    }
}

pub(super) fn parse_batch(output: &[u8], count: usize) -> Result<Vec<VersionContent>, String> {
    let broken = || "Git failed".to_owned();
    let mut rest = output;
    let mut contents = Vec::with_capacity(count);
    for _ in 0..count {
        let end = rest.iter().position(|&b| b == b'\n').ok_or_else(broken)?;
        let header = String::from_utf8_lossy(&rest[..end]);
        rest = &rest[end + 1..];
        if header.ends_with(" missing") || header.ends_with(" ambiguous") {
            contents.push(VersionContent::Absent);
            continue;
        }
        let size: usize = (header.rsplit(' ').next())
            .and_then(|size| size.parse().ok())
            .ok_or_else(broken)?;
        let body = rest.get(..size).ok_or_else(broken)?;
        contents.push(VersionContent::Bytes(body.to_vec()));
        rest = rest.get(size + 1..).ok_or_else(broken)?;
    }
    Ok(contents)
}
