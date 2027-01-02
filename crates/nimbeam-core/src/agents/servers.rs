use crate::*;
use serde_json::{Map, Value, json};

/// Holds a dollar sign, so that Claude leaves the placeholders of other programs alone.
const DOLLAR: &str = "NIMBEAM_DOLLAR";

pub fn is_variable(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn is_address(text: &str) -> bool {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"));
    rest.is_some_and(|s| !s.is_empty() && !s.starts_with('/'))
        && !text.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// Splits a command line at spaces. Quotes keep words together and backslashes mean themselves.
pub fn split_command(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(q) if q == c => quote = None,
            None if matches!(c, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    let whole = quote.is_none() && !line.contains('\0');
    (whole && words.first().is_some_and(|w| !w.is_empty())).then_some(words)
}

/// The name under which Claude and Codex find a value without using it themselves.
fn hidden(name: &str) -> String {
    format!("NIMBEAM_MCP_{name}")
}

impl Server {
    pub fn named_well(&self) -> bool {
        !self.name.is_empty()
            && !self.name.eq_ignore_ascii_case("nimbeam")
            && self
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    }

    pub fn usable(&self) -> bool {
        let target = if self.url.is_empty() {
            split_command(&self.command).is_some()
        } else {
            is_address(&self.url)
        };
        target && self.named_well()
    }

    /// The environment variables this server needs.
    pub fn variables(&self) -> impl Iterator<Item = &str> {
        let (env, token) = if self.url.is_empty() {
            (&self.env[..], None)
        } else {
            (&[][..], Some(&self.token))
        };
        let names = env.iter().chain(token).map(String::as_str);
        names.filter(|name| is_variable(name))
    }

    fn words(&self) -> (String, Vec<String>) {
        let mut words = split_command(&self.command).unwrap_or_default().into_iter();
        (words.next().unwrap_or_default(), words.collect())
    }
}

impl Job {
    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        let found = self.values.iter().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    }

    /// The named variables of a server that have a value.
    fn known<'a>(&'a self, server: &'a Server) -> impl Iterator<Item = (&'a str, &'a str)> {
        let names = server.variables();
        names.filter_map(|name| Some((name, self.value(name)?)))
    }
}

/// Options that name a file, with the text of the file.
pub(crate) fn run_files(job: &Job) -> Vec<(&'static str, String)> {
    let mut files = Vec::new();
    let option = match job.seat.agent {
        Agent::Claude => "--append-system-prompt-file",
        Agent::Pi => "--append-system-prompt",
        _ => return files,
    };
    if !job.instructions.is_empty() {
        files.push((option, job.instructions.clone()))
    }
    if job.seat.agent == Agent::Claude && (job.services.is_some() || !job.servers.is_empty()) {
        files.push(("--mcp-config", claude_servers(job).to_string()))
    }
    if job.seat.agent == Agent::Claude && (job.titling || job.listing) {
        files.push(("--settings", r#"{"disableAllHooks":true}"#.into()))
    }
    files
}

/// Variables the process needs so that its MCP servers and permissions work.
pub(crate) fn run_variables(job: &Job) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if job.servers.is_empty() {
        return out;
    }
    let agent = job.seat.agent;
    if matches!(agent, Agent::Claude | Agent::Codex) {
        let values = job.values.iter();
        out.extend(values.map(|(name, value)| (hidden(name), value.clone())));
    }
    match agent {
        Agent::Claude => out.push((DOLLAR.into(), "$".into())),
        Agent::Codex => {
            for (name, value) in &job.values {
                if std::env::var_os(name).is_none() && !replaces_sign_in(name) {
                    out.push((name.clone(), value.clone()))
                }
            }
        }
        Agent::OpenCode if job.mode != Mode::Bypass => {
            const RULES: &str = "OPENCODE_PERMISSION";
            let rules = crate::remote::variable(&job.folder, RULES).unwrap_or_default();
            let mut rules = match serde_json::from_str(&rules) {
                Ok(Value::Object(rules)) => rules,
                Ok(every @ Value::String(_)) => Map::from_iter([("*".into(), every)]),
                _ => Map::new(),
            };
            for server in &job.servers {
                rules.insert(format!("{}_*", server.name), "ask".into());
            }
            out.push((RULES.into(), Value::from(rules).to_string()))
        }
        _ => {}
    }
    out
}

/// Whether Codex would use this variable in place of the account of the user.
fn replaces_sign_in(name: &str) -> bool {
    Agent::Codex.profile().token_vars.contains(&name)
}

/// The servers as Claude reads them, with placeholders for all values.
fn claude_servers(job: &Job) -> Value {
    let plain = |text: String| text.replace("${", &format!("${{{DOLLAR}}}{{"));
    let mut all = Map::new();
    if let Some(link) = &job.services {
        all.insert("nimbeam".into(), link.claude());
    }
    for server in &job.servers {
        let known = job.known(server);
        let entry = if server.url.is_empty() {
            let (program, args) = server.words();
            let args: Vec<_> = args.into_iter().map(plain).collect();
            let env: Map<_, _> = known
                .map(|(name, _)| (name.into(), format!("${{{}}}", hidden(name)).into()))
                .collect();
            json!({"command":plain(program),"args":args,"env":env})
        } else {
            let headers: Map<_, _> = known
                .map(|(name, _)| {
                    let token = format!("Bearer ${{{}}}", hidden(name));
                    ("Authorization".into(), token.into())
                })
                .collect();
            json!({"type":"http","url":plain(server.url.clone()),"headers":headers})
        };
        all.insert(server.name.clone(), entry);
    }
    json!({ "mcpServers": all })
}

/// Adds the servers to the settings of a Codex thread.
pub(crate) fn codex_servers(job: &Job, params: &mut Value) {
    for server in &job.servers {
        let mut entry = if server.url.is_empty() {
            let (command, args) = server.words();
            let mut entry = json!({"command":command,"args":args});
            let mut names = Vec::new();
            for (name, value) in job.known(server) {
                if replaces_sign_in(name) {
                    entry["env"][name] = value.into()
                } else {
                    names.push(name)
                }
            }
            entry["env_vars"] = names.into();
            entry
        } else {
            let mut entry = json!({"url":server.url});
            for (name, _) in job.known(server) {
                entry["bearer_token_env_var"] = hidden(name).into()
            }
            entry
        };
        match job.mode {
            Mode::Ask => entry["default_tools_approval_mode"] = "prompt".into(),
            Mode::Bypass => entry["default_tools_approval_mode"] = "approve".into(),
            _ => {}
        }
        params["config"][format!("mcp_servers.{}", server.name)] = entry;
    }
}

pub(crate) fn acp_servers(job: &Job) -> Value {
    let mut all: Vec<_> = job.services.iter().map(ServiceLink::acp).collect();
    for server in &job.servers {
        let known = job.known(server);
        all.push(if server.url.is_empty() {
            let (program, args) = server.words();
            let command = locate(&program).unwrap_or(program);
            let env: Vec<_> = known
                .map(|(name, value)| json!({"name":name,"value":value}))
                .collect();
            json!({"name":server.name,"command":command,"args":args,"env":env})
        } else {
            let headers: Vec<_> = known
                .map(|(_, token)| json!({"name":"Authorization","value":format!("Bearer {token}")}))
                .collect();
            json!({"type":"http","name":server.name,"url":server.url,"headers":headers})
        });
    }
    all.into()
}
