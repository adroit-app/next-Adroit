//! What this machine's user does from the command line through the server:
//! listing sessions, pairing devices, listing them and forgetting them.

use std::io::BufRead;
use std::path::Path;
use std::time::{Duration, Instant};

use adroit_link::{Connection, Identity, byte_stream, connect, local};
use adroit_protocol::pairing::{PairingReply, PairingRequest};
use adroit_protocol::sessions::{Session, SessionsReply, SessionsRequest};
use tokio::net::UnixStream;

/// Links to the server whose state folder is `state`, as a client of its own
/// user.
async fn link(state: &Path) -> Result<Connection, String> {
    let socket = state.join(local::SOCKET_FILE);
    let stream = UnixStream::connect(&socket)
        .await
        .map_err(|e| format!("no server listens on {}: {e}", socket.display()))?;
    let server = local::server_in(state).map_err(|e| e.to_string())?;
    let (read, write) = byte_stream(stream);
    // A key of its own each time: the server registers this user's clients
    // with no pairing, so nothing needs to be kept.
    connect(read, write, &Identity::generate(), server)
        .await
        .map_err(|e| e.to_string())
}

async fn ask(connection: &Connection, request: PairingRequest) -> Result<PairingReply, String> {
    let mut stream = connection.open("pairing").map_err(|e| e.to_string())?;
    let request = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    stream.send(request).await.map_err(|e| e.to_string())?;
    let reply = stream
        .recv()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the server ended the stream with no answer")?;
    match serde_json::from_slice(&reply).map_err(|e| e.to_string())? {
        PairingReply::Refused { reason } => Err(reason),
        reply => Ok(reply),
    }
}

/// Opens pairing for `minutes` and asks the user for the code of each
/// request, until one pairs.
pub async fn pair(state: &Path, minutes: u64) -> Result<(), String> {
    let connection = link(state).await?;
    ask(
        &connection,
        PairingRequest::Open {
            seconds: minutes * 60,
        },
    )
    .await?;
    println!("Pairing is open for {minutes} minutes: ask to pair from the device.");
    // As long as the server keeps it open, which is no longer than it allows.
    let open = Duration::from_secs(minutes * 60).min(adroit_server::pairing::LONGEST);
    let result = approve_one(&connection, Instant::now() + open).await;
    let _ = ask(&connection, PairingRequest::Close).await;
    result
}

/// Asks for the code of each request until one pairs, or `closes` passes
/// with no request left to ask about.
async fn approve_one(connection: &Connection, closes: Instant) -> Result<(), String> {
    let mut asked = std::collections::BTreeSet::new();
    loop {
        let PairingReply::Waiting { requests } = ask(connection, PairingRequest::Waiting).await?
        else {
            return Err("the server answered something other than the waiting requests".into());
        };
        let Some(request) = requests.into_iter().find(|r| !asked.contains(&r.id)) else {
            if Instant::now() >= closes {
                return Err("pairing closed with no device paired".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        asked.insert(request.id);
        println!(
            "{} ({}) asks to pair. Type the code it shows, or nothing to refuse:",
            request.name, request.client
        );
        let Some(code) = read_line().await? else {
            ask(connection, PairingRequest::Reject { id: request.id }).await?;
            return Err("no code was typed".into());
        };
        let code = code.trim();
        if code.is_empty() {
            ask(connection, PairingRequest::Reject { id: request.id }).await?;
            println!("Refused {}.", request.name);
            continue;
        }
        match ask(
            connection,
            PairingRequest::Approve {
                id: request.id,
                code: code.to_string(),
            },
        )
        .await
        {
            Ok(_) => {
                println!("Paired {}.", request.name);
                return Ok(());
            }
            Err(reason) => println!("Not paired: {reason}"),
        }
    }
}

/// The next line the user types, or `None` once input ends.
async fn read_line() -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(line)),
            Err(e) => Err(e.to_string()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

pub async fn devices(state: &Path) -> Result<(), String> {
    let connection = link(state).await?;
    let PairingReply::Peers { peers } = ask(&connection, PairingRequest::Peers).await? else {
        return Err("the server answered something other than the devices".into());
    };
    for peer in peers {
        println!("{}  {}", peer.client, peer.name);
    }
    Ok(())
}

pub async fn forget(state: &Path, client: String) -> Result<(), String> {
    let connection = link(state).await?;
    ask(&connection, PairingRequest::Forget { client }).await?;
    Ok(())
}

pub async fn sessions(state: &Path) -> Result<(), String> {
    let connection = link(state).await?;
    let mut stream = connection.open("sessions").map_err(|e| e.to_string())?;
    let request = serde_json::to_vec(&SessionsRequest::List).map_err(|e| e.to_string())?;
    stream.send(request).await.map_err(|e| e.to_string())?;
    let reply = stream
        .recv()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the server ended the stream with no answer")?;
    match serde_json::from_slice(&reply).map_err(|e| e.to_string())? {
        SessionsReply::Sessions { sessions } => {
            for session in &sessions {
                println!("{}", line(session));
            }
            Ok(())
        }
        SessionsReply::Refused { reason } => Err(reason),
        _ => Err("the server answered something other than the sessions".into()),
    }
}

/// A session as `sessions` shows it: its id, whether it runs and waits on
/// the user, its agent and where it works.
fn line(session: &Session) -> String {
    let state = match (session.running, session.waiting) {
        (true, true) => "waiting",
        (true, false) => "running",
        (false, _) => "stopped",
    };
    format!(
        "{}  {state}  {}  {}",
        session.id, session.agent, session.cwd
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(running: bool, waiting: bool) -> Session {
        Session {
            id: "s1".into(),
            cwd: "/work".into(),
            agent: "claude".into(),
            started: 0,
            running,
            waiting,
        }
    }

    #[test]
    fn a_session_is_shown_with_whether_it_runs_and_waits_on_the_user() {
        assert_eq!(line(&session(true, false)), "s1  running  claude  /work");
        assert_eq!(line(&session(true, true)), "s1  waiting  claude  /work");
        assert_eq!(line(&session(false, false)), "s1  stopped  claude  /work");
    }
}
