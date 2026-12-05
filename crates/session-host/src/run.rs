//! The session host as a process: the hub behind a Unix socket, with the
//! agent on the other end of its standard input and output.
//!
//! Both sides speak newline-delimited JSON: clients the envelope of
//! `adroit-protocol`, the agent ACP's stdio transport. One task owns the hub
//! and handles every event in the order it arrives, so what every client
//! sees is in one order.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use adroit_protocol::session::{AcpRevision, SessionReply, SessionRequest};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};

use crate::hub::{Hub, Out};
use crate::log::Log;
use crate::router::ClientId;

pub struct Config {
    /// Where clients connect.
    pub socket: PathBuf,
    /// The session's log.
    pub log: PathBuf,
    /// About how many bytes the log keeps.
    pub cap: u64,
    /// The program that speaks ACP on its standard input and output, and its
    /// arguments.
    pub agent: Vec<String>,
    /// The directory the agent runs in; the session host's own when `None`.
    pub cwd: Option<PathBuf>,
    /// The revision of ACP the agent speaks, named to every client.
    pub acp: AcpRevision,
}

enum Event {
    Connected(
        mpsc::UnboundedSender<SessionReply>,
        oneshot::Sender<ClientId>,
    ),
    Request(ClientId, SessionRequest),
    Gone(ClientId),
    Agent(Value),
    AgentEnded,
}

/// Runs the session until its agent ends or a client stops it; the agent is
/// stopped with it.
pub async fn run(config: Config) -> io::Result<()> {
    let log = Log::open(config.log, config.cap)?;
    let mut hub = Hub::new(log, config.acp);

    let Some((program, args)) = config.agent.split_first() else {
        return Err(io::Error::other("no agent program to run"));
    };
    let mut agent = Command::new(program);
    if let Some(cwd) = &config.cwd {
        agent.current_dir(cwd);
    }
    let mut agent = agent
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut agent_in = agent.stdin.take().expect("piped");
    let agent_out = agent.stdout.take().expect("piped");

    // A socket left behind by a host that is gone would refuse the bind.
    let _ = std::fs::remove_file(&config.socket);
    let listener = UnixListener::bind(&config.socket)?;
    // Gone with the host however it ends, so a socket on disk means a host
    // that listens.
    let _unlink = Unlink(config.socket.clone());

    let (events, mut inbox) = mpsc::unbounded_channel();
    tokio::spawn(read_agent(agent_out, events.clone()));
    tokio::spawn(accept(listener, events));

    let mut clients: HashMap<ClientId, mpsc::UnboundedSender<SessionReply>> = HashMap::new();
    while let Some(event) = inbox.recv().await {
        let out = match event {
            Event::Connected(sender, id) => {
                let client = hub.connect();
                clients.insert(client, sender);
                let _ = id.send(client);
                continue;
            }
            Event::Gone(client) => {
                clients.remove(&client);
                hub.disconnect(client);
                continue;
            }
            Event::Request(client, request) => hub.from_client(client, request, now())?,
            Event::Agent(acp) => hub.from_agent(acp, now())?,
            Event::AgentEnded => return Ok(()),
        };
        for out in out {
            match out {
                Out::Client(client, reply) => {
                    if let Some(sender) = clients.get(&client) {
                        let _ = sender.send(reply);
                    }
                }
                Out::Agent(acp) => write_line(&mut agent_in, &acp).await?,
                Out::End => return Ok(()),
            }
        }
    }
    Ok(())
}

async fn read_agent(out: ChildStdout, events: mpsc::UnboundedSender<Event>) {
    let mut lines = BufReader::new(out).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        // ACP's stdio transport is one JSON message per line; anything else
        // is not ACP, and the session has no use for it.
        if let Ok(acp) = serde_json::from_str(&line) {
            let _ = events.send(Event::Agent(acp));
        }
    }
    let _ = events.send(Event::AgentEnded);
}

async fn accept(listener: UnixListener, events: mpsc::UnboundedSender<Event>) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(serve(stream, events.clone()));
    }
}

async fn serve(stream: UnixStream, events: mpsc::UnboundedSender<Event>) {
    let (read, mut write) = stream.into_split();
    let (sender, mut replies) = mpsc::unbounded_channel();
    let (id, client) = oneshot::channel();
    if events.send(Event::Connected(sender, id)).is_err() {
        return;
    }
    let Ok(client) = client.await else {
        return;
    };
    let writer = tokio::spawn(async move {
        while let Some(reply) = replies.recv().await {
            if write_line(&mut write, &reply).await.is_err() {
                break;
            }
        }
    });
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        // A line that is not a request ends the connection rather than
        // being guessed at.
        let Ok(request) = serde_json::from_str(&line) else {
            break;
        };
        if events.send(Event::Request(client, request)).is_err() {
            break;
        }
    }
    let _ = events.send(Event::Gone(client));
    writer.abort();
}

async fn write_line(
    to: &mut (impl AsyncWrite + Unpin),
    message: &impl serde::Serialize,
) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line).await?;
    to.flush().await
}

struct Unlink(PathBuf);

impl Drop for Unlink {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
