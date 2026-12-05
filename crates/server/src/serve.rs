//! A machine's server: it admits this user's clients on the socket in its
//! state folder and routes each stream they open.
//!
//! What lives in the state folder:
//!
//! - `key`, the server's key, and `server.json`, its fingerprint for this
//!   user's clients to read;
//! - `peers.json`, the clients it knows;
//! - `link.sock`, where this user's clients link;
//! - `sessions/`, each running session's host socket and log.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use adroit_link::{Accepted, Connection, Identity, PeerFile, Server, Stream, byte_stream, local};
use adroit_protocol::sessions::SessionsRequest;
use tokio::net::UnixListener;

use crate::relay::{relay, socket_for};
use crate::sessions::{Agent, Sessions};

/// The folder in `state` that holds the session hosts' sockets and logs.
pub fn sessions_in(state: &Path) -> PathBuf {
    state.join("sessions")
}

/// Serves from `state` until the listening socket fails. Sessions are
/// started with `agents`, each in a session host that `host` runs.
pub async fn serve(
    state: PathBuf,
    host: Vec<String>,
    agents: BTreeMap<String, Agent>,
) -> io::Result<()> {
    private_dir(&state)?;
    private_dir(&sessions_in(&state))?;
    let identity = Identity::load_or_create(state.join("key")).map_err(io::Error::other)?;
    let peers = Arc::new(PeerFile::open(state.join("peers.json"))?);
    // The fingerprint is left before the socket listens, so a client that
    // finds the socket can always read whom it is linking to.
    local::publish(&state, &identity)?;
    let socket = state.join(local::SOCKET_FILE);
    // A socket left behind by a server that is gone would refuse the bind.
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    let server = Arc::new(Server::new(identity, peers));
    let sessions = Arc::new(Sessions {
        dir: sessions_in(&state),
        host,
        agents,
    });
    loop {
        let (stream, _) = listener.accept().await?;
        let server = server.clone();
        let sessions = sessions.clone();
        tokio::spawn(async move {
            let Ok(origin) = local::origin_of(&stream) else {
                return;
            };
            let (read, write) = byte_stream(stream);
            if let Ok(Accepted::Link(connection)) = server.accept(read, write, origin).await {
                route(connection, sessions).await;
            }
        });
    }
}

/// Answers every stream the client opens on `connection`, until it closes.
async fn route(mut connection: Connection, sessions: Arc<Sessions>) {
    while let Some(stream) = connection.accept().await {
        let sessions = sessions.clone();
        tokio::spawn(async move { answer(stream, &sessions).await });
    }
}

async fn answer(stream: Stream, sessions: &Sessions) {
    if stream.name() == "sessions" {
        return answer_sessions(stream, sessions).await;
    }
    match socket_for(&sessions.dir, stream.name()) {
        // The relay resets the stream itself when the session is not running.
        Some(socket) => {
            let _ = relay(stream, &socket).await;
        }
        None => stream.reset("this server serves no such stream"),
    }
}

/// Answers the one request a `sessions` stream carries, and ends it.
async fn answer_sessions(mut stream: Stream, sessions: &Sessions) {
    let Ok(Some(message)) = stream.recv().await else {
        return;
    };
    let Ok(request) = serde_json::from_slice::<SessionsRequest>(&message) else {
        stream.reset("the request does not read");
        return;
    };
    let reply = sessions.answer(request).await;
    if let Ok(reply) = serde_json::to_vec(&reply) {
        let _ = stream.send(reply).await;
    }
    stream.finish();
}

/// Makes `dir`, readable by this user alone: it holds the server's key and
/// the sockets that admit this user's clients with no pairing.
fn private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
