//! The tools with which agents run programs that outlive their turn, ask the user and reach the
//! settings.
//! A hidden mode of the application offers them over MCP and passes each call to the open window.

use crate::settings_tool::{SETTINGS, parse_settings, settings_tool};
use crate::*;
use nimbeam_locale::{mark, t};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env,
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU16, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

pub const SERVICE_ARG: &str = "--services";
pub(crate) const SERVICE_VAR: &str = "NIMBEAM_SERVICES";
const SERVICE: &str = "service";
const ASK: &str = "ask";
const CALL_BYTES: u64 = 1 << 20;
const PROGRESS: Duration = Duration::from_secs(10);

/// The port on this computer that takes the calls.
static PORT: AtomicU16 = AtomicU16::new(0);

/// Connects a program on a host with the calls of this computer.
pub(crate) fn open_call() -> io::Result<TcpStream> {
    TcpStream::connect((Ipv4Addr::LOCALHOST, PORT.load(Ordering::Relaxed)))
}

/// How one run reaches its tools. The address holds the port and the token of the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceLink {
    program: String,
    pub(crate) address: String,
    tools: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    Start(String),
    /// The output of one service, or the list of all when no id is given.
    Output(Option<u32>),
    Stop(u32),
    Ask(Box<Enquiry>),
    ReadSettings(String),
    ChangeSettings(Value),
    App(AppAction),
    Computer(Act),
}

/// A call that waits for its answer.
pub struct ServiceCall {
    token: String,
    tool: String,
    arguments: Value,
    /// Where the agent that calls works.
    pub folder: String,
    stream: TcpStream,
    gone: Arc<AtomicBool>,
}

/// Receives the calls of running agents. Every run has a token of its own.
pub struct Services {
    program: String,
    port: u16,
    /// Each with its mode, token and folder.
    runs: Vec<(Seat, Mode, String, String)>,
    calls: Receiver<ServiceCall>,
    /// Whether agents may operate the applications of this computer.
    pub computer: bool,
}

/// The tools of a run. Claude and Pi have their own way to ask. Only the agent the user talks to
/// acts in the app.
fn offered(seat: Seat, mode: Mode, computer: bool) -> Vec<&'static str> {
    let mut tools = vec![SETTINGS];
    if seat.part.is_none() {
        tools.push(APP)
    }
    if mode != Mode::ReadOnly {
        tools.push(SERVICE)
    }
    if computer && seat.part.is_none() && mode != Mode::ReadOnly {
        tools.push(COMPUTER)
    }
    if !matches!(seat.agent, Agent::Claude | Agent::Pi) {
        tools.push(ASK)
    }
    tools
}

fn ask_tool() -> Value {
    json!({
        "name": ASK,
        "description": "Ask the user one question and wait for the answer. The user picks from your options or types an answer. Use it when you need a decision or a preference before you go on.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "question": {"type": "string"},
                "options": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "label": {"type": "string", "description": "A few words. This is what you get back."},
                            "description": {"type": "string", "description": "What the option means."}
                        },
                        "required": ["label"]
                    }
                },
                "multiple": {"type": "boolean", "description": "Whether the user may pick more than one option."}
            },
            "required": ["question"]
        }
    })
}

fn tool(name: &str, schema: &str) -> Value {
    let shell = if cfg!(windows) {
        "Command line for start. It runs in cmd.exe in the folder you work in."
    } else {
        "Command line for start. It runs in the user's shell in the folder you work in."
    };
    json!({
        "name": name,
        "description": "Start, read or stop a long-running program such as a dev server. It runs in the user's Nimbeam terminal and keeps running after your turn ends. Use it instead of a background shell command. Run builds, tests and other work that ends in your normal shell.",
        schema: {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["start", "output", "stop"], "description": "output without an id lists the services of this conversation."},
                "command": {"type": "string", "description": shell},
                "id": {"type": "integer", "description": "Service id for output and stop."}
            },
            "required": ["action"]
        }
    })
}

/// The tools as a Pi extension registers them.
pub(crate) fn pi_tools(here: bool) -> Value {
    let mut tools = vec![
        tool("nimbeam_service", "parameters"),
        settings_tool("nimbeam_settings", "parameters"),
        app_tool("nimbeam_app", "parameters"),
    ];
    if here {
        tools.push(computer_tool("nimbeam_computer", "parameters"))
    }
    tools.into()
}

fn parse_ask(arguments: &Value) -> Result<ServiceAction, String> {
    let text = text_at(arguments, "question").trim();
    if text.is_empty() {
        return Err("ask needs a question.".into());
    }
    let mut options = Vec::<OptionRow>::new();
    for option in rows(&arguments["options"]) {
        let label = text_at(option, "label").trim();
        if label.is_empty() || options.iter().any(|row| row.label == label) {
            return Err("Each option needs a label of its own.".into());
        }
        options.push(OptionRow {
            label: label.into(),
            description: text_at(option, "description").into(),
            ..Default::default()
        })
    }
    Ok(ServiceAction::Ask(Box::new(Enquiry {
        text: text.into(),
        multiple: arguments["multiple"] == true,
        options,
        ..Default::default()
    })))
}

fn parse(arguments: &Value) -> Result<ServiceAction, String> {
    let id = &arguments["id"];
    let id = id
        .as_u64()
        .or_else(|| id.as_str()?.parse().ok())
        .and_then(|id| u32::try_from(id).ok());
    match text_at(arguments, "action") {
        "start" => match text_at(arguments, "command").trim() {
            "" => Err("start needs a command.".into()),
            command if command.contains('\0') => Err("The command is not valid.".into()),
            command => Ok(ServiceAction::Start(command.into())),
        },
        "output" => Ok(ServiceAction::Output(id)),
        "stop" => id
            .map(ServiceAction::Stop)
            .ok_or_else(|| "stop needs the id of a service.".into()),
        _ => Err("The action must be start, output or stop.".into()),
    }
}

fn parse_call(tool: &str, arguments: &Value) -> Result<ServiceAction, String> {
    match tool {
        ASK => parse_ask(arguments),
        SETTINGS => parse_settings(arguments),
        APP => parse_app(arguments),
        COMPUTER => parse_computer(arguments),
        _ => parse(arguments),
    }
}

/// Whether agents report this tool under this name.
fn is_named(name: &str, tool: &str) -> bool {
    let starts = [
        "mcp__nimbeam__",
        "nimbeam__",
        "nimbeam_",
        "nimbeam-",
        "nimbeam/",
        "nimbeam.",
    ];
    starts.iter().any(|s| name.strip_prefix(s) == Some(tool))
        || name.strip_suffix(" (nimbeam MCP Server)") == Some(tool)
}

/// The tool and its input, when an agent reports them inside a general call of a server.
fn inner_call(input: &Value) -> Option<(&str, &Value)> {
    let whole = input.as_object()?.len() == 3 && text_at(input, "ServerName") == "nimbeam";
    let arguments = input.get("Arguments").filter(|_| whole)?;
    Some((input.get("ToolName")?.as_str()?, arguments))
}

/// The step the timeline shows for a call of one of these tools.
pub(crate) fn service_step(name: &str, input: &Value) -> Option<String> {
    if let Some((tool, input)) = inner_call(input) {
        return service_step(&format!("nimbeam_{tool}"), input);
    }
    if is_named(name, ASK) {
        let question = headline(text_at(input, "question"), 120);
        return Some(format!("{}  {question}", mark!("Ask")));
    }
    if is_named(name, SETTINGS) {
        let topic = text_at(input, "read");
        let step = if topic.is_empty() {
            t!("Change")
        } else {
            topic
        };
        return Some(format!("{}  {step}", mark!("Settings")));
    }
    if is_named(name, APP) {
        let words = ["do", "query", "prompt", "path"].map(|field| text_at(input, field));
        let words = words.join(" ");
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        return Some(format!("Nimbeam  {}", headline(&words, 120)));
    }
    if is_named(name, COMPUTER) {
        let words = ["do", "app", "text", "direction"].map(|field| text_at(input, field));
        let words: Vec<_> = words.into_iter().filter(|w| !w.is_empty()).collect();
        return Some(format!(
            "{}  {}",
            mark!("Computer"),
            headline(&words.join(" "), 120)
        ));
    }
    is_named(name, SERVICE).then(|| {
        let words = format!("{} {}", text_at(input, "action"), text_at(input, "command"));
        format!("{}  {}", mark!("Service"), headline(words.trim(), 120))
    })
}

/// Whether a permission request of an ACP agent is about this tool and nothing else.
pub(crate) fn names_tool(call: &Value, tool: &str) -> bool {
    let raw = &call["rawInput"];
    let (named, input) = inner_call(raw).map_or_else(
        || {
            let is = |field| is_named(text_at(call, field), tool);
            (is("title") || is("name"), raw)
        },
        |(name, input)| (name == tool, input),
    );
    let known: &[&str] = match tool {
        ASK => &["question", "options", "multiple"],
        SETTINGS => &["read", "change"],
        APP => &APP_FIELDS,
        COMPUTER => &COMPUTER_FIELDS,
        _ => &["action", "command", "id"],
    };
    named
        && parse_call(tool, input).is_ok()
        && input
            .as_object()
            .is_some_and(|fields| fields.keys().all(|k| known.contains(&k.as_str())))
}

impl ServiceLink {
    /// Whether a permission request is about a tool of this run.
    pub(crate) fn offers(&self, call: &Value) -> bool {
        self.tools.iter().any(|tool| names_tool(call, tool))
    }

    /// The names under which Claude and Pi know the tools.
    pub(crate) fn names(&self, start: &str) -> String {
        let names = self.tools.iter().map(|tool| format!("{start}{tool}"));
        names.collect::<Vec<_>>().join(",")
    }

    fn args(&self) -> Vec<&str> {
        [SERVICE_ARG].iter().chain(&self.tools).copied().collect()
    }

    /// The server as Claude reads it. The address stays out of the arguments of the process.
    pub(crate) fn claude(&self) -> Value {
        json!({
            "command": self.program,
            "args": self.args(),
            "env": {SERVICE_VAR: format!("${{{SERVICE_VAR}}}")},
            "alwaysLoad": true
        })
    }

    pub(crate) fn codex(&self) -> Value {
        json!({
            "command": self.program,
            "args": self.args(),
            "env": {SERVICE_VAR: self.address},
            "tool_timeout_sec": 86400,
            "default_tools_approval_mode": "approve"
        })
    }

    pub(crate) fn acp(&self) -> Value {
        json!({
            "name": "nimbeam",
            "command": self.program,
            "args": self.args(),
            "env": [{"name": SERVICE_VAR, "value": self.address}]
        })
    }
}

impl Services {
    /// Listens on this computer only. `program` is the application itself.
    pub fn start(program: String, notify: Arc<dyn Fn() + Send + Sync>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        PORT.store(port, Ordering::Relaxed);
        let (tx, calls) = mpsc::channel();
        thread::Builder::new().spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let (tx, notify) = (tx.clone(), notify.clone());
                let _ = thread::Builder::new().spawn(move || receive(stream, &tx, &*notify));
            }
        })?;
        Ok(Self {
            program,
            port,
            runs: vec![],
            calls,
            computer: false,
        })
    }

    pub(crate) fn admit(&mut self, seat: Seat, mode: Mode, folder: &str) -> Option<ServiceLink> {
        let tools = offered(seat, mode, self.operates(folder));
        let (program, port) = if remote::is_remote(folder) {
            remote::tool_place(folder)?
        } else {
            (self.program.clone(), self.port)
        };
        let token = crate::random_key().ok()?;
        let address = format!("{port}:{token}");
        self.dismiss(seat);
        self.runs.push((seat, mode, token, folder.into()));
        Some(ServiceLink {
            program,
            address,
            tools,
        })
    }

    /// Whether an agent in this folder may operate applications. One on a host never may.
    pub(crate) fn operates(&self, folder: &str) -> bool {
        self.computer && !remote::is_remote(folder)
    }

    pub(crate) fn dismiss(&mut self, seat: Seat) {
        self.runs.retain(|run| run.0 != seat)
    }

    /// The next valid call of a running agent. All others are answered here.
    pub fn next_call(&mut self) -> Option<(Seat, Mode, ServiceAction, ServiceCall)> {
        while let Ok(mut call) = self.calls.try_recv() {
            let Some(run) = self.runs.iter().find(|run| run.2 == call.token) else {
                call.reply("This turn is over.", true);
                continue;
            };
            let (seat, mode) = (run.0, run.1);
            call.folder.clone_from(&run.3);
            if !offered(seat, mode, self.operates(&call.folder)).contains(&call.tool.as_str()) {
                call.reply("This tool is not available.", true);
                continue;
            }
            match parse_call(&call.tool, &call.arguments) {
                Ok(action) => return Some((seat, mode, action, call)),
                Err(error) => call.reply(&error, true),
            }
        }
        None
    }
}

impl ServiceCall {
    /// Whether the agent no longer waits.
    pub fn gone(&self) -> bool {
        self.gone.load(Ordering::Relaxed)
    }

    pub fn reply(self, text: &str, error: bool) {
        let text = match host_of(&self.folder) {
            Some(host) => text.replace(&remote_folder(&host, "/"), "/"),
            None => text.into(),
        };
        self.send(&json!({"text":text,"error":error}))
    }

    /// Answers with a JPEG picture below the text.
    pub fn reply_picture(self, text: &str, picture: &[u8]) {
        let mut data = String::new();
        push_base64(&mut data, picture);
        self.send(&json!({"text":text,"error":false,"picture":data}))
    }

    fn send(mut self, answer: &Value) {
        let _ = self.stream.write_all(answer.to_string().as_bytes());
    }
}

/// An agent never waits for a call that nobody answers.
impl Drop for ServiceCall {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn receive(
    stream: TcpStream,
    calls: &Sender<ServiceCall>,
    notify: &(dyn Fn() + Send + Sync),
) -> Option<()> {
    stream
        .set_write_timeout(Some(Duration::from_secs(1)))
        .ok()?;
    // On Windows each copy of a socket has a time limit of its own.
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    reader.get_ref().set_read_timeout(Some(PROGRESS)).ok()?;
    let mut line = String::new();
    reader.by_ref().take(CALL_BYTES).read_line(&mut line).ok()?;
    let mut call: Value = serde_json::from_str(&line).ok()?;
    let gone = Arc::new(AtomicBool::new(false));
    let token = text_at(&call, "token").into();
    let tool = text_at(&call, "tool").into();
    let arguments = call["arguments"].take();
    reader.get_ref().set_read_timeout(None).ok()?;
    calls
        .send(ServiceCall {
            token,
            tool,
            arguments,
            folder: String::new(),
            stream,
            gone: gone.clone(),
        })
        .ok()?;
    notify();
    let _ = io::copy(&mut reader, &mut io::sink());
    gone.store(true, Ordering::Relaxed);
    notify();
    Some(())
}

type Waiting = Arc<Mutex<HashMap<String, TcpStream>>>;

/// Offers the tools named in the arguments over standard input and output until the agent closes
/// them.
pub fn serve_tool() -> io::Result<()> {
    let tools: Vec<_> = env::args().skip(2).collect();
    let address = env::var(SERVICE_VAR).unwrap_or_default();
    let waiting = Waiting::default();
    for line in io::stdin().lock().lines() {
        let Ok(message) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let method = text_at(&message, "method");
        let params = &message["params"];
        let Some(id) = message.get("id") else {
            if method == "notifications/cancelled"
                && let Some(stream) = lock(&waiting).remove(&encode(&params["requestId"]))
            {
                let _ = stream.shutdown(Shutdown::Both);
            }
            continue;
        };
        let result = match method {
            "initialize" => json!({
                "protocolVersion": params["protocolVersion"],
                "capabilities": {"tools": {}},
                "instructions": "Nimbeam is the app the user talks to you in. Its settings tool covers looks, shortcuts, agents, prompts, MCP servers and workflows, its app tool other threads, files, changes and the terminal. Replies render LaTeX, mermaid, csv and media links. Tables of 2 to 5 columns with one unit per column can be charted.",
                "serverInfo": {"name": "nimbeam", "version": env!("CARGO_PKG_VERSION")}
            }),
            "ping" => json!({}),
            "tools/list" => {
                let list = tools.iter().map(|name| match name.as_str() {
                    ASK => ask_tool(),
                    SETTINGS => settings_tool(SETTINGS, "inputSchema"),
                    APP => app_tool(APP, "inputSchema"),
                    COMPUTER => computer_tool(COMPUTER, "inputSchema"),
                    _ => tool(SERVICE, "inputSchema"),
                });
                json!({"tools": list.collect::<Vec<_>>()})
            }
            "tools/call" if tools.iter().any(|name| name == text_at(params, "name")) => {
                match call(&address, text_at(params, "name"), &params["arguments"]) {
                    Ok((stream, copy)) => {
                        lock(&waiting).insert(encode(id), copy);
                        let (id, waiting) = (id.clone(), waiting.clone());
                        let progress = params["_meta"]["progressToken"].clone();
                        thread::Builder::new()
                            .spawn(move || answer(stream, id, progress, &waiting))?;
                        continue;
                    }
                    Err(_) => outcome("Nimbeam could not be reached.", true),
                }
            }
            "" => continue,
            _ => {
                send(
                    &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown request."}}),
                );
                continue;
            }
        };
        send(&json!({"jsonrpc":"2.0","id":id,"result":result}));
    }
    Ok(())
}

fn lock(waiting: &Waiting) -> std::sync::MutexGuard<'_, HashMap<String, TcpStream>> {
    waiting.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send(message: &Value) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{message}").and_then(|()| out.flush());
}

fn outcome(text: &str, error: bool) -> Value {
    json!({"content":[{"type":"text","text":text}],"isError":error})
}

/// Sends one call and returns the connection with a copy that can end it.
fn call(address: &str, tool: &str, arguments: &Value) -> io::Result<(TcpStream, TcpStream)> {
    let (port, token) = address.split_once(':').ok_or(ErrorKind::InvalidInput)?;
    let port: u16 = port.parse().map_err(|_| ErrorKind::InvalidInput)?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(PROGRESS))?;
    let line = format!(
        "{}\n",
        json!({"token":token,"tool":tool,"arguments":arguments})
    );
    if line.len() as u64 > CALL_BYTES {
        return Err(ErrorKind::InvalidInput.into());
    }
    stream.write_all(line.as_bytes())?;
    let copy = stream.try_clone()?;
    Ok((stream, copy))
}

/// Waits for the window, which may first have to ask the user, and reports progress meanwhile.
fn answer(mut stream: TcpStream, id: Value, progress: Value, waiting: &Waiting) {
    let mut bytes = Vec::new();
    let mut passes = 0;
    while let Err(error) = stream.read_to_end(&mut bytes) {
        if !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
            break;
        }
        if !progress.is_null() {
            passes += 1;
            send(
                &json!({"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":progress,"progress":passes}}),
            );
        }
    }
    // A cancelled call gets no answer.
    if lock(waiting).remove(&encode(&id)).is_none() {
        return;
    }
    let result = match serde_json::from_slice::<Value>(&bytes) {
        Ok(mut v) => {
            let mut result = outcome(text_at(&v, "text"), v["error"] == true);
            if let Value::String(data) = v["picture"].take()
                && let Value::Array(content) = &mut result["content"]
            {
                content.push(json!({"type":"image","mimeType":"image/jpeg","data":data}))
            }
            result
        }
        Err(_) => outcome("Nimbeam closed the connection.", true),
    };
    send(&json!({"jsonrpc":"2.0","id":id,"result":result}));
}
