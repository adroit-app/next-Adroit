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
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use adroit_protocol::session::{AcpRevision, SessionReply, SessionRequest};
use serde_json::Value;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};

use crate::hub::{Hub, Out};
use crate::line::Line;
use crate::log::Log;
use crate::router::ClientId;

pub struct Config {
    /// Where clients connect.
    pub socket: PathBuf,
    /// The session's log.
    pub log: PathBuf,
    /// About how many bytes the log keeps.
    pub cap: u64,
    /// The most bytes one message may hold, from a client or from the agent;
    /// [`MAX_ENTRY`] unless set.
    pub max_entry: u64,
    /// The program that speaks ACP on its standard input and output, and its
    /// arguments.
    pub agent: Vec<String>,
    /// The directory the agent runs in; the session host's own when `None`.
    pub cwd: Option<PathBuf>,
    /// The revision of ACP the agent speaks, named to every client.
    pub acp: AcpRevision,
}

/// The most bytes one message may hold unless set otherwise. The largest
/// request a Claude model takes is 32 MB, so a tool result larger than this
/// could not go back to a model as it is anyway.
pub const MAX_ENTRY: u64 = 32 << 20;

enum Event {
    Connected(Outbox, oneshot::Sender<ClientId>),
    Request(ClientId, SessionRequest),
    Gone(ClientId),
    Agent(Value),
    AgentEnded,
    AgentUnwritable(io::Error),
    AgentTooLarge,
}

/// Runs the session until its agent ends or a client stops it; the agent is
/// stopped with it.
pub async fn run(config: Config) -> io::Result<()> {
    let log = Log::open(config.log, config.cap)?;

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
    let max_entry = usize::try_from(config.max_entry).unwrap_or(usize::MAX);
    let mut agent_out = crate::line::Lines::new(
        BufReader::new(agent.stdout.take().expect("piped")),
        max_entry,
    );

    // The session is opened before any client is let in, so every client
    // finds it open; a host whose agent opens none ends, saying why.
    let cwd = match &config.cwd {
        Some(cwd) => std::path::absolute(cwd)?,
        None => std::env::current_dir()?,
    };
    let opened = crate::handshake::open(&mut agent_in, &mut agent_out, &cwd).await?;
    let mut hub = Hub::new(log, config.acp, opened.session, opened.initialized);
    for acp in opened.early {
        hub.from_agent(acp, now())?;
    }

    // A socket left behind by a host that is gone would refuse the bind.
    let _ = std::fs::remove_file(&config.socket);
    let listener = UnixListener::bind(&config.socket)?;
    // Gone with the host however it ends, so a socket on disk means a host
    // that listens.
    let _unlink = Unlink(config.socket.clone());

    let (events, mut inbox) = mpsc::unbounded_channel();
    tokio::spawn(read_agent(agent_out, events.clone()));
    // Written apart from the events, so an agent that stops reading holds up
    // no client, nor a client's stop.
    // Room for the largest message and then some.
    let backlog_max = config.max_entry.saturating_mul(2);
    let (to_agent, backlog) = {
        let (to_agent, queued) = mpsc::unbounded_channel();
        let backlog = Arc::new(AtomicU64::new(0));
        tokio::spawn(write_agent(
            agent_in,
            queued,
            backlog.clone(),
            events.clone(),
        ));
        (to_agent, backlog)
    };
    // Room for a replay of the whole log and what follows it; a client
    // further behind than that is let go, to catch up from the log.
    let limit = config.cap.saturating_mul(2);
    tokio::spawn(accept(listener, events, limit, max_entry));

    let mut clients: HashMap<ClientId, Outbox> = HashMap::new();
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
            Event::AgentUnwritable(e) => return Err(e),
            Event::AgentTooLarge => return Err(crate::handshake::too_large()),
        };
        // Whether a client is too far behind is judged once per event, before
        // anything of it is queued, so what one event sends (a whole replay,
        // say) reaches a client that keeps up, however large it is.
        let mut sent: HashMap<ClientId, u64> = HashMap::new();
        for out in out {
            match out {
                Out::Client(client, reply) => {
                    if !sent.contains_key(&client)
                        && clients.get(&client).is_some_and(Outbox::behind)
                    {
                        // Dropping its outbox cuts the client off.
                        clients.remove(&client);
                    }
                    let (Some(outbox), Ok(line)) = (clients.get(&client), line_of(&reply)) else {
                        continue;
                    };
                    *sent.entry(client).or_default() += line.len() as u64;
                    outbox.push(line);
                }
                Out::Agent(acp) => {
                    let mut line = serde_json::to_vec(&acp)?;
                    line.push(b'\n');
                    let len = line.len() as u64;
                    // An agent this far behind its input has stopped taking
                    // it; the session ends rather than hold the input.
                    if backlog.fetch_add(len, Ordering::AcqRel) + len > backlog_max {
                        return Err(io::Error::other("the agent takes no more input"));
                    }
                    let _ = to_agent.send(line);
                }
                Out::End => return Ok(()),
            }
        }
        for (client, bytes) in sent {
            if let Some(outbox) = clients.get_mut(&client) {
                outbox.sent_at_once(bytes);
            }
        }
    }
    Ok(())
}

async fn write_agent(
    mut agent_in: ChildStdin,
    mut queued: mpsc::UnboundedReceiver<Vec<u8>>,
    backlog: Arc<AtomicU64>,
    events: mpsc::UnboundedSender<Event>,
) {
    while let Some(line) = queued.recv().await {
        let written = agent_in.write_all(&line).await;
        let written = match written {
            Ok(()) => agent_in.flush().await,
            Err(e) => Err(e),
        };
        backlog.fetch_sub(line.len() as u64, Ordering::AcqRel);
        if let Err(e) = written {
            let _ = events.send(Event::AgentUnwritable(e));
            return;
        }
    }
}

async fn read_agent(
    mut lines: crate::line::Lines<BufReader<ChildStdout>>,
    events: mpsc::UnboundedSender<Event>,
) {
    while let Ok(Some(line)) = lines.next().await {
        // ACP's stdio transport is one JSON message per line; anything else
        // is not ACP, and the session has no use for it.
        let Line::Whole(line) = line else {
            let _ = events.send(Event::AgentTooLarge);
            return;
        };
        if let Ok(acp) = serde_json::from_slice(&line) {
            let _ = events.send(Event::Agent(acp));
        }
    }
    let _ = events.send(Event::AgentEnded);
}

async fn accept(
    listener: UnixListener,
    events: mpsc::UnboundedSender<Event>,
    limit: u64,
    max_entry: usize,
) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(serve(stream, events.clone(), limit, max_entry));
    }
}

/// The replies on their way to one client. Dropping it closes the queue and
/// cuts the client off.
struct Outbox {
    sender: mpsc::UnboundedSender<Vec<u8>>,
    queued: Arc<AtomicU64>,
    /// How many bytes may wait before the client counts as behind: the
    /// outbox's limit over the most it was ever sent at once, so a client
    /// is not cut while it is still taking a replay larger than the limit.
    allowance: u64,
    limit: u64,
    /// Never sent: its being dropped is what tells the connection to end.
    _cut: oneshot::Sender<()>,
}

impl Outbox {
    /// Whether more than its allowance still waits to be written.
    fn behind(&self) -> bool {
        self.queued.load(Ordering::Acquire) > self.allowance
    }

    /// Records that one event sent the client `bytes`.
    fn sent_at_once(&mut self, bytes: u64) {
        self.allowance = self.allowance.max(self.limit.saturating_add(bytes));
    }

    fn push(&self, line: Vec<u8>) {
        self.queued.fetch_add(line.len() as u64, Ordering::AcqRel);
        let _ = self.sender.send(line);
    }
}

fn line_of(reply: &SessionReply) -> serde_json::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(reply)?;
    line.push(b'\n');
    Ok(line)
}

async fn serve(
    stream: UnixStream,
    events: mpsc::UnboundedSender<Event>,
    limit: u64,
    max_entry: usize,
) {
    let (read, mut write) = stream.into_split();
    let (sender, mut replies) = mpsc::unbounded_channel::<Vec<u8>>();
    let queued = Arc::new(AtomicU64::new(0));
    let (cut, cut_off) = oneshot::channel();
    let outbox = Outbox {
        sender,
        queued: queued.clone(),
        allowance: limit,
        limit,
        _cut: cut,
    };
    let (id, client) = oneshot::channel();
    if events.send(Event::Connected(outbox, id)).is_err() {
        return;
    }
    let Ok(client) = client.await else {
        return;
    };
    let mut writer = tokio::spawn(async move {
        while let Some(line) = replies.recv().await {
            if write.write_all(&line).await.is_err() || write.flush().await.is_err() {
                break;
            }
            queued.fetch_sub(line.len() as u64, Ordering::AcqRel);
        }
    });
    let mut lines = crate::line::Lines::new(BufReader::new(read), max_entry);
    let read = async {
        loop {
            match lines.next().await {
                Ok(Some(Line::Whole(line))) => {
                    // A line that is not a request ends the connection rather
                    // than being guessed at.
                    let Ok(request) = serde_json::from_slice(&line) else {
                        break false;
                    };
                    if events.send(Event::Request(client, request)).is_err() {
                        break false;
                    }
                }
                Ok(Some(Line::TooLong)) => break false,
                Ok(None) => break true,
                Err(_) => break false,
            }
        }
    };
    let ended = tokio::select! {
        ended = read => ended,
        // The client fell too far behind, or the host is ending.
        _ = cut_off => false,
    };
    let _ = events.send(Event::Gone(client));
    if ended {
        // A client that ended its side is sent the answers to what it asked:
        // they were queued before it was gone, and the queue closes after them.
        // One that does not read them is not waited on for long.
        if tokio::time::timeout(DRAIN, &mut writer).await.is_err() {
            writer.abort();
        }
    } else {
        writer.abort();
    }
}

/// How long a client that ended its side is given to take its answers.
const DRAIN: std::time::Duration = std::time::Duration::from_secs(10);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outbox_is_behind_once_more_than_its_limit_waits_and_no_longer_once_written() {
        let (sender, mut written) = mpsc::unbounded_channel();
        let (cut, _cut_off) = oneshot::channel();
        let queued = Arc::new(AtomicU64::new(0));
        let outbox = Outbox {
            sender,
            queued: queued.clone(),
            allowance: 10,
            limit: 10,
            _cut: cut,
        };

        outbox.push(vec![0; 6]);
        outbox.push(vec![0; 4]);
        assert!(!outbox.behind());
        outbox.push(vec![0; 1]);
        assert!(outbox.behind());

        let line = written.try_recv().unwrap();
        queued.fetch_sub(line.len() as u64, Ordering::AcqRel);
        assert!(!outbox.behind());
    }

    #[test]
    fn an_outbox_sent_more_than_its_limit_at_once_is_behind_only_past_that() {
        let (sender, _written) = mpsc::unbounded_channel();
        let (cut, _cut_off) = oneshot::channel();
        let mut outbox = Outbox {
            sender,
            queued: Arc::new(AtomicU64::new(0)),
            allowance: 10,
            limit: 10,
            _cut: cut,
        };

        outbox.push(vec![0; 30]);
        outbox.sent_at_once(30);
        assert!(!outbox.behind());
        outbox.push(vec![0; 10]);
        assert!(!outbox.behind());
        outbox.push(vec![0; 1]);
        assert!(outbox.behind());
    }
}
