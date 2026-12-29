//! Notices of a desktop with `org.freedesktop.Notifications` on its session bus. One thread shows
//! and removes them.
use super::{Command, TOKEN, clicked};
use async_channel::Receiver;
use futures_lite::{StreamExt, stream};
use std::{collections::HashMap, pin::pin};
use zbus::{Connection, Message, Proxy, Result, zvariant::Value};

const SERVICE: &str = "org.freedesktop.Notifications";

enum Input {
    Command(Command),
    Signal(Message),
    /// The program that shows the notices ended.
    Gone,
}

pub fn start() -> impl Fn(Command) + Send + Sync {
    let (queue, commands) = async_channel::unbounded();
    let run = move || {
        zbus::block_on(async {
            // The first notice connects, and so does the next one after a lost connection.
            while let Ok(command) = commands.recv().await {
                if let Command::Send(note) = command {
                    let _ = serve(note, &commands).await;
                }
            }
        })
    };
    let _ = std::thread::Builder::new().spawn(run);
    move |command| {
        let _ = queue.try_send(command);
    }
}

/// Shows `first` and follows the commands and the clicks until the connection is lost.
async fn serve(first: crate::Note, commands: &Receiver<Command>) -> Result<()> {
    let bus = Connection::session().await?;
    let path = "/org/freedesktop/Notifications";
    let proxy = Proxy::new(&bus, SERVICE, path, SERVICE).await?;
    let signals = proxy.receive_all_signals().await?.map(Input::Signal);
    let owners = proxy.receive_owner_changed().await?;
    let owners = owners.filter_map(|owner| owner.is_none().then_some(Input::Gone));
    let commands = stream::once(Command::Send(first)).chain(commands.clone());
    let commands = commands.map(Input::Command);
    let mut inputs = pin!(signals.or(owners).or(commands));
    // The number of each shown notice by thread.
    let mut shown = HashMap::new();
    while let Some(input) = inputs.next().await {
        let result = match input {
            Input::Command(Command::Send(note)) => show(&proxy, &note, &mut shown).await,
            Input::Command(Command::Forget(thread)) => match shown.remove(&thread) {
                Some(id) => proxy.call_noreply("CloseNotification", &(id,)).await,
                None => Ok(()),
            },
            Input::Signal(message) => {
                hear(&message, &mut shown);
                Ok(())
            }
            Input::Gone => {
                shown.clear();
                Ok(())
            }
        };
        if let Err(error @ zbus::Error::InputOutput(_)) = result {
            return Err(error);
        }
    }
    Ok(())
}

async fn show(proxy: &Proxy<'_>, note: &crate::Note, shown: &mut HashMap<u64, u32>) -> Result<()> {
    let known: Vec<String> = proxy.call("GetCapabilities", &()).await?;
    let mut body = note.body.replace('\0', "");
    if known.iter().any(|name| name == "body-markup") {
        body = body
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
    let id: u32 = proxy
        .call(
            "Notify",
            &(
                crate::NAME,
                shown.get(&note.thread).copied().unwrap_or(0),
                "",
                note.title.replace('\0', ""),
                body,
                ["default", ""].as_slice(),
                HashMap::<&str, Value<'_>>::new(),
                -1i32,
            ),
        )
        .await?;
    shown.insert(note.thread, id);
    Ok(())
}

fn hear(message: &Message, shown: &mut HashMap<u64, u32>) {
    let (header, body) = (message.header(), message.body());
    let thread = |id| {
        shown
            .iter()
            .find(|entry| *entry.1 == id)
            .map(|entry| *entry.0)
    };
    match header.member().map(|name| name.as_str()) {
        Some("ActivationToken") => {
            if let Ok((id, token)) = body.deserialize::<(u32, String)>()
                && thread(id).is_some()
                && let Ok(mut kept) = TOKEN.lock()
            {
                *kept = Some(token)
            }
        }
        Some("ActionInvoked") => {
            if let Ok((id, "default")) = body.deserialize::<(u32, &str)>()
                && let Some(thread) = thread(id)
            {
                clicked(thread)
            }
        }
        Some("NotificationClosed") => {
            if let Ok((id, _)) = body.deserialize::<(u32, u32)>() {
                shown.retain(|_, known| *known != id)
            }
        }
        _ => {}
    }
}
