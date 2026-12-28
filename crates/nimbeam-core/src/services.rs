//! The tool with which agents run programs that outlive their turn.
//! A hidden mode of the application offers it over MCP and passes each call to the open window.

use crate::*;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env,
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

pub const SERVICE_ARG: &str = "--services";
pub(crate) const SERVICE_VAR: &str = "NIMBEAM_SERVICES";
const TOOL: &str = "service";
const CALL_BYTES: u64 = 65_536;
const PROGRESS: Duration = Duration::from_secs(10);

/// How one run reaches the tool. The address holds the port and the token of the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceLink {
    program: String,
    pub(crate) address: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    Start(String),
    /// The output of one service, or the list of all when no id is given.
    Output(Option<u32>),
    Stop(u32),
}

/// A call that waits for its answer.
pub struct ServiceCall {
    token: String,
    arguments: Value,
    stream: TcpStream,
    gone: Arc<AtomicBool>,
}

/// Receives the calls of running agents. Every run has a token of its own.
pub struct Services {
    program: String,
    port: u16,
    runs: Vec<(Seat, Mode, String)>,
    calls: Receiver<ServiceCall>,
}

fn tool(name: &str, schema: &str) -> Value {
    let shell = if cfg!(windows) {
        "Command line for start. It runs in cmd.exe in the folder of the conversation."
    } else {
        "Command line for start. It runs in the user's shell in the folder of the conversation."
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

/// The tool as a Pi extension registers it.
pub(crate) fn pi_tool() -> Value {
    tool("nimbeam_service", "parameters")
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

/// The names under which agents report this tool.
fn is_service(name: &str) -> bool {
    matches!(
        name,
        "mcp__nimbeam__service"
            | "nimbeam_service"
            | "nimbeam__service"
            | "nimbeam-service"
            | "nimbeam/service"
            | "nimbeam.service"
            | "service (nimbeam MCP Server)"
    )
}

/// The step the timeline shows for a call of this tool.
pub(crate) fn service_step(name: &str, input: &Value) -> Option<String> {
    is_service(name).then(|| {
        let words = format!("{} {}", text_at(input, "action"), text_at(input, "command"));
        format!("Service  {}", headline(words.trim(), 120))
    })
}

/// Whether a permission request of an ACP agent is about this tool and nothing else.
pub(crate) fn names_service(call: &Value) -> bool {
    let input = &call["rawInput"];
    (is_service(text_at(call, "title")) || is_service(text_at(call, "name")))
        && parse(input).is_ok()
        && input.as_object().is_some_and(|fields| {
            fields
                .keys()
                .all(|k| matches!(k.as_str(), "action" | "command" | "id"))
        })
}

impl ServiceLink {
    /// The server as Claude reads it. The address stays out of the arguments of the process.
    pub(crate) fn claude(&self) -> String {
        json!({"mcpServers":{"nimbeam":{
            "command": self.program,
            "args": [SERVICE_ARG],
            "env": {SERVICE_VAR: format!("${{{SERVICE_VAR}}}")},
            "alwaysLoad": true
        }}})
        .to_string()
    }

    pub(crate) fn codex(&self) -> Value {
        json!({
            "command": self.program,
            "args": [SERVICE_ARG],
            "env": {SERVICE_VAR: self.address},
            "tool_timeout_sec": 86400,
            "default_tools_approval_mode": "approve"
        })
    }

    pub(crate) fn acp(&self) -> Value {
        json!([{
            "name": "nimbeam",
            "command": self.program,
            "args": [SERVICE_ARG],
            "env": [{"name": SERVICE_VAR, "value": self.address}]
        }])
    }
}

impl Services {
    /// Listens on this computer only. `program` is the application itself.
    pub fn start(program: String, notify: Arc<dyn Fn() + Send + Sync>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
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
        })
    }

    pub(crate) fn admit(&mut self, seat: Seat, mode: Mode) -> Option<ServiceLink> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).ok()?;
        let token = blake3::Hash::from_bytes(bytes).to_hex().to_string();
        let address = format!("{}:{token}", self.port);
        self.dismiss(seat);
        self.runs.push((seat, mode, token));
        Some(ServiceLink {
            program: self.program.clone(),
            address,
        })
    }

    pub(crate) fn dismiss(&mut self, seat: Seat) {
        self.runs.retain(|run| run.0 != seat)
    }

    /// The next valid call of a running agent. All others are answered here.
    pub fn next_call(&mut self) -> Option<(Seat, Mode, ServiceAction, ServiceCall)> {
        while let Ok(call) = self.calls.try_recv() {
            let Some(&(seat, mode, _)) = self.runs.iter().find(|run| run.2 == call.token) else {
                call.reply("This turn is over.", true);
                continue;
            };
            match parse(&call.arguments) {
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

    pub fn reply(mut self, text: &str, error: bool) {
        let _ = self
            .stream
            .write_all(json!({"text":text,"error":error}).to_string().as_bytes());
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn receive(
    stream: TcpStream,
    calls: &Sender<ServiceCall>,
    notify: &(dyn Fn() + Send + Sync),
) -> Option<()> {
    stream.set_read_timeout(Some(PROGRESS)).ok()?;
    stream
        .set_write_timeout(Some(Duration::from_secs(1)))
        .ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.by_ref().take(CALL_BYTES).read_line(&mut line).ok()?;
    let mut call: Value = serde_json::from_str(&line).ok()?;
    let gone = Arc::new(AtomicBool::new(false));
    let token = text_at(&call, "token").into();
    let arguments = call["arguments"].take();
    stream.set_read_timeout(None).ok()?;
    calls
        .send(ServiceCall {
            token,
            arguments,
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

/// Offers the tool over standard input and output until the agent closes them.
pub fn serve_tool() -> io::Result<()> {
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
                "serverInfo": {"name": "nimbeam", "version": env!("CARGO_PKG_VERSION")}
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": [tool(TOOL, "inputSchema")]}),
            "tools/call" if text_at(params, "name") == TOOL => {
                match call(&address, &params["arguments"]) {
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
fn call(address: &str, arguments: &Value) -> io::Result<(TcpStream, TcpStream)> {
    let (port, token) = address.split_once(':').ok_or(ErrorKind::InvalidInput)?;
    let port: u16 = port.parse().map_err(|_| ErrorKind::InvalidInput)?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(PROGRESS))?;
    let line = format!("{}\n", json!({"token":token,"arguments":arguments}));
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
        Ok(v) => outcome(text_at(&v, "text"), v["error"] == true),
        Err(_) => outcome("Nimbeam closed the connection.", true),
    };
    send(&json!({"jsonrpc":"2.0","id":id,"result":result}));
}
