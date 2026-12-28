//! The side of the host.

use super::{
    Host,
    call::{Call, LOGIN, PROXY_VARIABLE, Prepare, Request, Run},
    gate::keep_gate,
};
#[cfg(unix)]
use crate::runtime::Group;
use crate::{
    ENSEMBLE, Environment, Member, changes, configure_proxy, data_dir, files, locate,
    runtime::{
        RunFile, has_proxy,
        locate::{home_dir, member_command},
        read_login, setup_command,
    },
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
    process::Command,
    sync::OnceLock,
    time::Duration,
};

/// The variables of the login shell that this computer passes to the programs it starts here.
const PASSED: [&str; 10] = [
    "PATH",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "BASH_MAX_TIMEOUT_MS",
    "OPENCODE_PERMISSION",
    "NIMBEAM_HOME",
    "XDG_STATE_HOME",
    "XDG_CONFIG_HOME",
];

/// The mode in which this program starts an agent.
const HOLD: &str = if cfg!(unix) { "hold" } else { "run" };

fn passed(name: &str) -> bool {
    PASSED.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// Continues as this program with the variables of the login shell, in the mode that the second
/// argument names.
#[cfg(unix)]
fn log_in() -> io::Error {
    use std::os::unix::process::CommandExt;
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(e) => return e,
    };
    let others = read_login().into_iter().filter(|(name, _)| !passed(name));
    Command::new(program)
        .args(std::env::args_os().skip(2))
        .envs(others)
        .exec()
}

/// Runs the part of the program that its first argument names. Returns the exit code.
pub fn serve() -> io::Result<i32> {
    let setting = std::env::var(PROXY_VARIABLE).unwrap_or_default();
    configure_proxy(&setting, &Environment::default());
    let mut modes = std::env::args().skip(1);
    #[cfg(unix)]
    let mode = modes.next();
    #[cfg(unix)]
    if mode.as_deref() == Some(LOGIN) {
        return Err(log_in());
    }
    // A program on Windows is started with these variables.
    #[cfg(not(unix))]
    let mode = modes.find(|mode| mode != LOGIN);
    match mode.as_deref() {
        None => {
            let input = standard_input()?;
            winc_backend::remote::serve(io::BufReader::new(input), io::stdout())?;
            Ok(0)
        }
        Some("call") => {
            let request: Request = serde_json::from_reader(io::stdin().lock())?;
            io::stdout().write_all(answer(request)?.as_bytes())?;
            Ok(0)
        }
        // A lost connection ends this process by force, and the next one then ends the agent.
        #[cfg(unix)]
        Some("run") => {
            use std::os::unix::process::CommandExt;
            let mut command = Command::new(std::env::current_exe()?);
            command.args([HOLD, &std::process::id().to_string()]);
            wait(command.process_group(0), "The agent")
        }
        Some(HOLD) => {
            let run: Run = header()?;
            crate::know_custom_agents(run.custom.as_slice());
            if locate(run.agent.program()).is_none() {
                let agent = run.agent.label();
                return Err(io::Error::other(format!("{agent} is not installed here.")));
            }
            let mut args = run.args;
            if run.custom.is_some() {
                args = crate::custom_arguments(run.agent)
            }
            if run.agent == crate::Agent::Pi {
                args.extend(["--extension".into(), crate::agents::pi::pi_extension()?])
            }
            let mut files = Vec::new();
            for (option, text) in run.files {
                let file = RunFile::new(&text)?;
                args.extend([option, file.path().into()]);
                files.push(file)
            }
            let member = Member {
                agent: run.agent,
                account: 0,
            };
            let mut command = member_command(member, args, &run.folder)?;
            command.envs(run.variables);
            if run.agent == crate::Agent::DeepSeek
                && let Some(key) = std::env::var_os(crate::DEEPSEEK_VARIABLE)
            {
                command.env(crate::DEEPSEEK_VARIABLE, key);
            }
            #[cfg(unix)]
            return hold(&mut command, modes.next(), run.agent.program());
            #[cfg(windows)]
            wait(&mut command, run.agent.program())
        }
        Some("setup") => {
            let p: Prepare = header()?;
            let mut command = setup_command(&p.command, &p.copy, &p.origin);
            wait(&mut command, "The shell")
        }
        Some("gate") => {
            keep_gate()?;
            Ok(0)
        }
        Some(_) => Ok(2),
    }
}

fn wait(command: &mut Command, name: &str) -> io::Result<i32> {
    let status = command.status().map_err(|e| not_started(e, name))?;
    Ok(status.code().unwrap_or(1))
}

fn not_started(e: io::Error, name: &str) -> io::Error {
    io::Error::new(e.kind(), format!("{name} could not start: {e}"))
}

/// Runs an agent for as long as the process `parent` lives.
#[cfg(unix)]
fn hold(command: &mut Command, parent: Option<String>, name: &str) -> io::Result<i32> {
    let (group, child) = Group::spawn(command).map_err(|e| not_started(e, name))?;
    let (send, ended) = std::sync::mpsc::channel();
    group.reap(child, move |code| _ = send.send(code))?;
    loop {
        if let Ok(code) = ended.recv_timeout(Duration::from_millis(500)) {
            return Ok(code.unwrap_or(1));
        }
        if parent.as_deref() != Some(&std::os::unix::process::parent_id().to_string()) {
            group.abort()
        }
    }
}

/// Standard input without a buffer, so that what follows the header reaches the child.
pub(super) fn standard_input() -> io::Result<File> {
    #[cfg(unix)]
    let input = std::os::fd::AsFd::as_fd(&io::stdin()).try_clone_to_owned()?;
    #[cfg(windows)]
    let input = std::os::windows::io::AsHandle::as_handle(&io::stdin()).try_clone_to_owned()?;
    Ok(input.into())
}

/// Reads the length and the JSON text that come before the input of the child.
fn header<T: DeserializeOwned>() -> io::Result<T> {
    let mut input = standard_input()?;
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let mut text = vec![0; u32::from_le_bytes(size) as usize];
    input.read_exact(&mut text)?;
    Ok(serde_json::from_slice(&text)?)
}

fn answer(
    Request {
        folder,
        trusted,
        call,
    }: Request,
) -> io::Result<String> {
    fn json(value: &impl Serialize) -> serde_json::Result<String> {
        serde_json::to_string(value)
    }
    changes::trust_all(&trusted);
    let folder = folder.as_str();
    Ok(match call {
        Call::Host(names) => json(&describe(&names)?)?,
        Call::Git(work) => json(&changes::do_git_work(folder, work, None))?,
        Call::Changes(sources) => json(&changes::list_changes(folder, &sources))?,
        Call::Change(c, file) => json(&changes::load_change(folder, &c, &file))?,
        Call::Find(c, needle, first, files) => {
            json(&changes::search_changes(folder, &c, &needle, first, &files))?
        }
        Call::Pull => json(&changes::look_up_pull(folder, None))?,
        Call::CreatePull(branch, text) => json(&changes::create_pull(&branch, &text, None))?,
        Call::Files => json(&files::list_files(folder))?,
        Call::Names => json(&files::file_names(folder))?,
        Call::Links(names) => json(&files::existing_links(folder, names))?,
        Call::Open(link) => json(&files::open_link(folder, &link))?,
        Call::File(job) => json(&job.perform())?,
        Call::Branch => json(&files::read_branch(folder).map_err(|e| e.to_string()))?,
        Call::Folders => json(&files::list_folders(folder).map_err(|e| e.to_string()))?,
    })
}

fn describe(names: &[String]) -> io::Result<Host> {
    let data = data_dir();
    for folder in [
        data.clone(),
        format!("{data}/attachments"),
        format!("{data}/runs"),
    ] {
        std::fs::create_dir_all(&folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?
        }
    }
    remove_old_runs(Path::new(&data));
    crate::remove_old_uploads(Path::new(&data));
    let mut variables = read_login();
    variables.retain(|(name, _)| passed(name) || names.contains(name));
    let path = variables.iter().find(|(name, _)| name == "PATH");
    let agents = crate::with_path(path.map(|(_, path)| path.as_str()), || {
        let names = ENSEMBLE.iter().map(|a| a.program());
        let found = names.filter(|name| locate(name).is_some());
        found.map(String::from).collect()
    });
    Ok(Host {
        home: home_dir().unwrap_or_default(),
        data,
        proxy: has_proxy(&variables),
        variables,
        agents,
        gate: OnceLock::new(),
    })
}

/// Removes files of runs that were cut off with their connection.
fn remove_old_runs(data: &Path) {
    let files = std::fs::read_dir(data.join("runs")).into_iter().flatten();
    for file in files.flatten() {
        let age = file.metadata().and_then(|m| m.modified()).ok();
        if age
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(86400))
        {
            let _ = std::fs::remove_file(file.path());
        }
    }
}
