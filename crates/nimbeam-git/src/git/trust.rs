//! 仓库配置的信任：找出会让 `git` 运行命令的设置和 hooks，记下用户信任了哪些仓库。
//!
//! 信任按 [`Risks::fingerprint`] 判断：配置或 hooks 变化以后指纹随之改变，需要用户重新确认。

use super::*;
use std::io::Read;
use std::time::Instant;

/// Maximum bytes read when snapshotting a local git config file.
const MAX_CONFIG_READ: u64 = 1 << 20;

/// 会让 `git` 运行命令的设置项，写成小写，`*` 代表任意一段名字。
///
/// 写法与 `git config` 输出的键名一致（小写，多级名字用 `.` 分隔）。只列可能运行任意命令的项；
/// `core.pager`、`core.editor` 这类只在交互时启动程序、后果较轻的同样列入，使后台进程不会
/// 启动它们。
const RISKY_KEYS: &[&str] = &[
    "core.fsmonitor",
    "core.hookspath",
    "core.sshcommand",
    "core.pager",
    "core.editor",
    "core.askpass",
    "core.gitproxy",
    "core.alternaterefscommand",
    "sequence.editor",
    "diff.external",
    "credential.helper",
    "credential.*.helper",
    "gpg.program",
    "gpg.*.program",
    "gpg.ssh.defaultkeycommand",
    "hook.*.command",
    "gc.recentobjectshook",
    "filter.*.clean",
    "filter.*.smudge",
    "filter.*.process",
    "diff.*.textconv",
    "diff.*.command",
    "merge.*.driver",
    "remote.*.uploadpack",
    "remote.*.receivepack",
    "remote.*.vcs",
    "uploadpack.packobjectshook",
    "protocol.allow",
    "protocol.*.allow",
];

/// `key`（`git config` 给出的小写名字）是否在 [`RISKY_KEYS`] 里。
fn risky_key(key: &str) -> bool {
    RISKY_KEYS
        .iter()
        .any(|pattern| match pattern.split_once(".*.") {
            Some((section, name)) => key
                .strip_prefix(section)
                .and_then(|k| k.strip_prefix('.'))
                .and_then(|k| k.rsplit_once('.'))
                .is_some_and(|(_, last)| last == name),
            None => key == *pattern,
        })
}

/// 按 Git 输出的顺序读取以 NUL 分隔的范围和配置项。
fn scoped_entries(stdout: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut fields = stdout.split(|&b| b == 0);
    std::iter::from_fn(move || Some((fields.next()?, fields.next()?)))
}

/// 从 `git config --list --show-scope -z` 的输出和 git 实际使用的 hooks 目录里找出 [`Risks`]。
///
/// 只看仓库自己的配置（`local`、`worktree` 范围，含 `include` 进来的文件），系统和用户范围的
/// 视为用户的选择；`core.fsmonitor` 是布尔值时运行的是 `git` 自带的监视进程，不计入。钩子目录
/// 由 [`hooks_dir`] 确定，其中 `git` 会作为钩子运行的可执行文件都计入（见 [`hook_name`]）。
/// `root` 是工作树的根目录，`default` 是共用的 git 目录下的 `hooks`，`home` 是 `root` 所在系统
/// 中用户的主目录。
pub(super) fn parse_risks(
    stdout: &[u8],
    root: &Path,
    default: Option<&Path>,
    home: Option<&Path>,
) -> Risks {
    let mut risks = Risks::default();
    // 指纹依次写入每项设置（`键\n值`）和每个 hook（名字、内容），各段之后跟一个 0 字节。
    // 记录顺序和分隔符不能改：指纹记在状态文件里，变了就要用户重新确认所有信任过的仓库。
    let mut fingerprint = Fnv::new();
    for (scope, entry) in scoped_entries(stdout) {
        if scope != b"local" && scope != b"worktree" {
            continue;
        }
        let entry = String::from_utf8_lossy(entry);
        let (key, value) = entry.split_once('\n').unwrap_or((&entry, ""));
        if !risky_key(key) {
            continue;
        }
        if key == "core.fsmonitor"
            && matches!(
                value.to_ascii_lowercase().as_str(),
                "" | "true" | "false" | "yes" | "no" | "on" | "off" | "1" | "0"
            )
        {
            continue;
        }
        if let Some(name) = key
            .strip_prefix("filter.")
            .and_then(|k| k.rsplit_once('.'))
            .map(|(name, _)| name.to_owned())
            && !risks.filters.contains(&name)
        {
            risks.filters.push(name);
        }
        risks.items.push(format!("{key} = {value}"));
        fingerprint.write(entry.as_bytes());
        fingerprint.push(0);
    }

    // 先只列出名字排好序，再逐个读内容喂进指纹：同一时刻只有一个 hook 的内容在内存里。
    let (dir, label) = hooks_dir(stdout, root, default, home).unzip();
    let mut hooks: Vec<(String, PathBuf)> = dir
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !hook_name(&name) {
                return None;
            }
            let path = entry.path();
            let metadata = std::fs::metadata(&path).ok()?;
            (metadata.is_file() && executable(&metadata)).then_some((name, path))
        })
        .collect();
    hooks.sort();
    for (name, path) in hooks {
        fingerprint.write(name.as_bytes());
        fingerprint.push(0);
        fingerprint.write(&std::fs::read(&path).unwrap_or_default());
        fingerprint.push(0);
        let label = label.as_deref().unwrap_or("hooks");
        risks.items.push(format!("{label}/{name}"));
    }

    risks.fingerprint = fingerprint.finish();
    risks
}

/// 名为 `name` 的文件是否可能被 `git` 作为钩子运行。
///
/// `git` 只运行与钩子同名的文件，钩子名中没有 `.`（见 githooks(5)）；Windows 上的 `git` 还会
/// 运行加上 `.exe`（不分大小写）的同名文件。`pre-commit.sample`、`pre-push.bak` 这类文件不会
/// 运行。不按已知钩子名的列表判断，以免 `git` 新增的钩子不被计入。
fn hook_name(name: &str) -> bool {
    let split = (name.len().checked_sub(4)).and_then(|at| name.split_at_checked(at));
    let name = match split {
        Some((stem, extension)) if extension.eq_ignore_ascii_case(".exe") => stem,
        _ => name,
    };
    !name.is_empty() && !name.contains('.')
}

/// 返回 `git` 实际运行钩子的目录，以及列出钩子时写在名字前面的路径。
///
/// 目录取最后一个 `core.hooksPath`（各范围都算，后出现的覆盖先出现的），列出时写配置里的原文；
/// 没有设置时是 `default`，写作 `hooks`。相对路径从工作树的根目录 `root` 算起；`~/` 开头的路径
/// 从 `home` 算起，`git` 同样按仓库所在系统中用户的主目录展开。系统和用户自己的配置里写的
/// 绝对路径是用户自己的钩子目录，不属于仓库，返回 `None`。
pub(super) fn hooks_dir(
    stdout: &[u8],
    root: &Path,
    default: Option<&Path>,
    home: Option<&Path>,
) -> Option<(PathBuf, String)> {
    let configured = scoped_entries(stdout)
        .filter_map(|(scope, entry)| Some((scope, entry.strip_prefix(b"core.hookspath\n")?)))
        .last();
    let Some((scope, value)) = configured.filter(|(_, value)| !value.is_empty()) else {
        return default.map(|dir| (dir.to_path_buf(), "hooks".to_owned()));
    };
    let value = String::from_utf8_lossy(value);
    let home = value
        .strip_prefix("~/")
        .and_then(|rest| Some(home?.join(rest)));
    let own = scope != b"local" && scope != b"worktree";
    let absolute = value.starts_with('/') || Path::new(value.as_ref()).is_absolute();
    let dir = match home {
        Some(_) if own => return None,
        Some(dir) => dir,
        None if absolute && own => return None,
        None => root.join(value.as_ref()),
    };
    let label = value.trim_end_matches('/').to_owned();
    Some((dir, label))
}

/// 把各范围的 `git config --list -z` 输出拼成 `--show-scope` 的格式：每项之前是范围的名字，
/// 各段之后跟一个 0 字节。
pub(super) fn join_scopes(scopes: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (scope, entries) in scopes {
        for entry in entries.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            out.extend_from_slice(scope.as_bytes());
            out.push(0);
            out.extend_from_slice(entry);
            out.push(0);
        }
    }
    out
}

/// 仓库的配置 `local`（`git config --list -z` 的输出）是否开启了 `extensions.worktreeConfig`。
pub(super) fn worktree_config(local: &[u8]) -> bool {
    local.split(|&b| b == 0).any(|entry| {
        let entry = String::from_utf8_lossy(entry);
        match entry.split_once('\n') {
            Some((key, value)) => {
                key == "extensions.worktreeconfig"
                    && matches!(
                        value.to_ascii_lowercase().as_str(),
                        "true" | "yes" | "on" | "1"
                    )
            }
            // 只写了键名的布尔项是真。
            None => entry == "extensions.worktreeconfig",
        }
    })
}

#[cfg(unix)]
fn executable(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    true
}

/// 仓库自己的配置里会让 `git` 运行命令的设置项和钩子。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Risks {
    /// 给用户看的每一项（`core.fsmonitor = …`、`hooks/pre-commit`）。
    pub items: Vec<String>,
    /// 仓库里的配置和 hooks 内容的哈希（FNV-1a，由 [`Fnv`] 计算）。
    ///
    /// 信任时记下该值；之后内容有变化时新算出的值与记录的不同，需要用户重新确认。
    pub fingerprint: u64,
    /// 仓库里定义的过滤器名（`filter.<名字>.*`）；仓库的配置不信任时清空这些过滤器的命令。
    pub(super) filters: Vec<String>,
}

impl Risks {
    /// 是否没有任何会运行命令的设置项和钩子；这样的仓库不需要询问用户。
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// 只有缺少 `commondir` 时才能确定工作树目录就是共用目录。
pub(super) fn common_dir(dir: &Path) -> Option<PathBuf> {
    match std::fs::read_to_string(dir.join("commondir")) {
        Ok(common) => Some(dir.join(common.trim())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(dir.to_owned()),
        Err(_) => None,
    }
}

type ConfigFiles = [Option<Vec<u8>>; 4];

#[derive(Debug)]
struct ConfigSnapshot {
    read: Instant,
    files: ConfigFiles,
    stdout: Arc<Vec<u8>>,
}

/// 缺失和空文件分开记录。读取失败或文件过大时只使用本次命令的结果。
fn config_file(path: PathBuf) -> Option<Option<Vec<u8>>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(None),
        Err(_) => return None,
    };
    let mut data = Vec::new();
    let read = file.take(MAX_CONFIG_READ + 1).read_to_end(&mut data).ok()?;
    if read as u64 > MAX_CONFIG_READ {
        return None;
    }
    Some(Some(data))
}

fn user_home() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(home) = std::env::var_os("USERPROFILE").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(home));
    }
    std::env::var_os("HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// 各仓库的配置检查结果和信任状态，[`Git`] 的各个副本共用。
#[derive(Debug, Default)]
pub struct Trust {
    configs: HashMap<PathBuf, ConfigSnapshot>,
    /// 最近一次检查出的 [`Risks`]，按仓库根目录。
    risks: HashMap<PathBuf, Arc<Risks>>,
    /// 用户信任的仓库和当时记下的 [`Risks::fingerprint`]。
    trusted: HashMap<PathBuf, u64>,
    /// `git` 不支持 `--show-scope` 的仓库：按范围分别读配置（见 [`Git::config_by_scope`]）。
    unscoped: HashSet<PathBuf>,
    /// 是否信任所有仓库的配置，见 [`Git::trust_all`]。
    all: bool,
}

impl Trust {
    /// Record that the user trusts `fingerprint` for the repository at `root`.
    pub fn record(&mut self, root: &Path, fingerprint: u64) {
        self.trusted.insert(trust_key(root), fingerprint);
    }
}

impl Git {
    /// 检查仓库 `root` 自己的配置（本地和工作树范围的设置、hooks 目录）里有没有会运行命令的
    /// 设置，记下结果供之后的命令使用。
    ///
    /// [`Git::status`] 每次都会先检查一遍。
    ///
    /// # Errors
    ///
    /// `git config` 运行失败时返回原因。
    pub fn inspect(&self, root: &Path) -> Result<Arc<Risks>, String> {
        self.inspect_with(root, &Cancel::default())
            .map(|(risks, _)| risks)
    }

    /// 使仓库 `root` 缓存的配置与风险检查失效（例如 `.git/config` 变更或手动完整刷新时）。
    pub fn invalidate_inspection(&self, root: &Path) {
        let key = trust_key(root);
        let mut trust = self.lock();
        trust.configs.remove(&key);
        trust.risks.remove(&key);
    }

    /// 状态查询复用同一次配置读取中的用户邮箱，后面的范围覆盖前面的范围。
    pub(super) fn inspect_with(
        &self,
        root: &Path,
        cancel: &Cancel,
    ) -> Result<(Arc<Risks>, String), String> {
        let key = trust_key(root);
        let dir = git_dir(root);
        let common = dir.as_deref().and_then(common_dir);
        let files = common
            .as_deref()
            .and_then(|common| self.config_files(root, common, dir.as_deref()?));
        let stdout = self.cached_config(root, &key, cancel, files)?;
        let hooks = common.or(dir).map(|d| d.join("hooks"));
        let home = user_home();
        let risks = Arc::new(parse_risks(
            &stdout,
            root,
            hooks.as_deref(),
            home.as_deref(),
        ));
        let email = scoped_entries(&stdout)
            .filter_map(|(_, entry)| entry.strip_prefix(b"user.email\n"))
            .last()
            .unwrap_or_default();
        let email = String::from_utf8_lossy(email).trim().to_lowercase();
        self.lock().risks.insert(key, risks.clone());
        Ok((risks, email))
    }

    fn config_files(&self, root: &Path, common: &Path, dir: &Path) -> Option<ConfigFiles> {
        let command = self.at(root);
        let env = |name: &str| {
            command.get_envs().find_map(|(k, v)| {
                (k == name)
                    .then_some(v?)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
        };
        let home = env("HOME").or_else(user_home)?;
        let xdg = env("XDG_CONFIG_HOME");
        let xdg = xdg.unwrap_or_else(|| home.join(".config"));
        Some([
            config_file(common.join("config"))?,
            config_file(dir.join("config.worktree"))?,
            config_file(home.join(".gitconfig"))?,
            config_file(root.join(xdg).join("git/config"))?,
        ])
    }

    fn cached_config(
        &self,
        root: &Path,
        key: &Path,
        cancel: &Cancel,
        files: Option<ConfigFiles>,
    ) -> Result<Arc<Vec<u8>>, String> {
        if cancel.is_cancelled() {
            return Err(describe(&RunError::Cancelled));
        }
        let Some(files) = files else {
            self.lock().configs.remove(key);
            return self.scoped_config(root, key, cancel).map(Arc::new);
        };
        {
            let mut trust = self.lock();
            if let Some(saved) = trust.configs.get(key)
                && saved.read.elapsed() < Duration::from_secs(60)
                && saved.files == files
            {
                return Ok(saved.stdout.clone());
            }
            trust.configs.remove(key);
        }
        let read = Instant::now();
        let stdout = Arc::new(self.scoped_config(root, key, cancel)?);
        if !cancel.is_cancelled()
            && !scoped_entries(&stdout).any(|(_, entry)| {
                entry.starts_with(b"include.") || entry.starts_with(b"includeif.")
            })
        {
            let mut trust = self.lock();
            // 分范围读取时会忽略部分命令的错误，不能复用结果。
            if !trust.unscoped.contains(key) {
                trust.configs.insert(
                    key.to_owned(),
                    ConfigSnapshot {
                        read,
                        files,
                        stdout: stdout.clone(),
                    },
                );
            }
        }
        Ok(stdout)
    }

    /// 仓库 `root` 各范围的配置，格式同 `git config --list --show-scope -z`。
    ///
    /// `--show-scope` 是 2.26 加入的：更早的 `git` 按用法错误退出（退出码 129）时改为按范围
    /// 分别读取（[`Git::config_by_scope`]），之后这个仓库直接这样读。
    fn scoped_config(&self, root: &Path, key: &Path, cancel: &Cancel) -> Result<Vec<u8>, String> {
        if !self.lock().unscoped.contains(key) {
            let mut command = self.at(root);
            command
                .args(["-c", "core.fsmonitor=false"])
                .args(["config", "--list", "--show-scope", "-z"])
                .stderr(Stdio::piped());
            let output = process::run(&mut command, Vec::new(), SHOW_TIMEOUT, cancel)
                .map_err(|e| describe(&e))?;
            match output.status.code() {
                Some(0) => return Ok(output.stdout),
                Some(129) => _ = self.lock().unscoped.insert(key.to_path_buf()),
                _ => return Err(failure(&output.stderr)),
            }
        }
        self.config_by_scope(root, cancel)
    }

    /// 分别读仓库 `root` 系统、用户、仓库和工作树范围的配置（各自 `include` 进来的文件算在同
    /// 一范围），拼成 `--show-scope` 的格式（[`join_scopes`]），指纹与之相同。
    ///
    /// 系统、用户的配置文件不存在时 `git` 报错，按没有配置处理；仓库的配置读不出时返回原因。
    pub(super) fn config_by_scope(&self, root: &Path, cancel: &Cancel) -> Result<Vec<u8>, String> {
        let list = |scope: &str| {
            let mut command = self.at(root);
            command.args(["config", scope, "--includes", "--list", "-z"]);
            self.run(&mut command, SHOW_TIMEOUT, cancel)
        };
        let system = list("--system");
        let global = list("--global");
        let local = list("--local")?;
        // 没有开启 `extensions.worktreeConfig` 时 `--worktree` 读的就是仓库的配置，不再读。
        let worktree = match worktree_config(&local) {
            true => list("--worktree").unwrap_or_default(),
            false => Vec::new(),
        };
        Ok(join_scopes(&[
            ("system", &system.unwrap_or_default()),
            ("global", &global.unwrap_or_default()),
            ("local", &local),
            ("worktree", &worktree),
        ]))
    }

    /// 设置是否信任所有仓库的配置：开启时各仓库的配置照常使用，不再要求用户确认。
    pub fn trust_all(&self, on: bool) {
        self.lock().all = on;
    }

    /// 记下用户信任了仓库 `root` 的 `fingerprint` 所对应的配置。
    ///
    /// 之后的命令在检查出的指纹与它相同时仍然运行；配置变化后指纹不同，需要重新确认。
    pub fn trust(&self, root: &Path, fingerprint: u64) {
        self.lock().record(root, fingerprint);
    }

    /// 撤销内存中对仓库 `root` 配置的信任，使后续操作立即重新按不可信处理。
    pub fn untrust(&self, root: &Path) {
        self.lock().trusted.remove(&trust_key(root));
    }

    /// 清除内存中所有仓库的信任记录。
    pub fn clear_trusted(&self) {
        self.lock().trusted.clear();
    }

    /// 仓库 `root` 的配置是否可以继续使用：没有会运行命令的设置，用户信任了现在的设置，或者
    /// 信任所有仓库（[`Git::trust_all`]）。
    ///
    /// 还没检查过时先检查；检查失败时按不可信处理。
    ///
    /// 返回不可信时检查出的 [`Risks`]，可以继续使用时返回 `None`。
    pub fn untrusted(&self, root: &Path) -> Option<Arc<Risks>> {
        let key = trust_key(root);
        let cached = {
            let trust = self.lock();
            if trust.all {
                return None;
            }
            trust.risks.get(&key).cloned()
        };
        let risks = match cached {
            Some(risks) => risks,
            None => self.inspect(root).unwrap_or_else(|_| {
                Arc::new(Risks {
                    items: vec!["Couldn't read the repository's configuration".to_owned()],
                    ..Risks::default()
                })
            }),
        };
        let trusted = self.lock().trusted.get(&key) == Some(&risks.fingerprint);
        (!risks.is_empty() && !trusted).then_some(risks)
    }

    /// 已检查过的仓库 `root` 是否不可信：检查出会运行命令的设置且用户没有信任现在的设置时返回
    /// 检查结果。
    ///
    /// 只读取检查结果，不运行 `git`，界面线程可以调用；还没检查过时返回 `None`。
    pub fn known_untrusted(&self, root: &Path) -> Option<Arc<Risks>> {
        let key = trust_key(root);
        let trust = self.lock();
        if trust.all {
            return None;
        }
        let risks = trust.risks.get(&key)?;
        let trusted = trust.trusted.get(&key) == Some(&risks.fingerprint);
        (!risks.is_empty() && !trusted).then(|| Arc::clone(risks))
    }

    /// 在会改动仓库的操作之前调用，仓库的配置不可信时拒绝。
    ///
    /// # Errors
    ///
    /// 仓库的配置不可信时返回要求用户确认的说明，其中列出会运行命令的设置项和 hooks。
    pub fn require_trust(&self, root: &Path) -> Result<(), String> {
        let key = trust_key(root);
        if self.lock().all {
            return Ok(());
        }
        let risks = self.inspect(root).unwrap_or_else(|_| {
            Arc::new(Risks {
                items: vec!["Couldn't read the repository's configuration".to_owned()],
                ..Risks::default()
            })
        });
        let trusted = self.lock().trusted.get(&key) == Some(&risks.fingerprint);
        if risks.is_empty() || trusted {
            Ok(())
        } else {
            let commands = risks.items.join(", ");
            Err(format!(
                "This repository runs programs automatically during Git operations ({commands}). Trust the repository first"
            ))
        }
    }

    /// 取锁；持锁的线程 panic 以后锁仍然可用，取回内层数据继续。
    fn lock(&self) -> std::sync::MutexGuard<'_, Trust> {
        self.trust.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Normalize the repository key so symlinks and relative paths share one trust entry.
fn trust_key(root: &Path) -> PathBuf {
    std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}
