//! The server as this user's clients reach it: through the socket in its
//! state folder, with no pairing.

use std::path::{Path, PathBuf};
use std::time::Duration;

use adroit_link::{Connection, Error, Identity, byte_stream, connect, local};
use adroit_protocol::session::{AcpRevision, SessionReply, SessionRequest};
use adroit_server::serve::serve;
use adroit_session_host::run::{Config, run};
use tokio::net::UnixStream;

fn start_host(sessions: &Path, id: &str) {
    let agent: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "session-host",
        "tests",
        "fake-agent.pl",
    ]
    .iter()
    .collect();
    std::fs::create_dir_all(sessions).unwrap();
    tokio::spawn(run(Config {
        socket: sessions.join(format!("{id}.sock")),
        log: sessions.join(format!("{id}.jsonl")),
        cap: u64::MAX,
        agent: vec!["perl".into(), agent.display().to_string()],
        cwd: None,
        acp: AcpRevision {
            protocol: 2,
            sdk: "test".into(),
        },
    }));
}

async fn wait_for(path: &Path) {
    for _ in 0..250 {
        if path.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{} never appeared", path.display());
}

async fn link(state: &Path) -> Connection {
    wait_for(&state.join(local::SOCKET_FILE)).await;
    let server = local::server_in(state).unwrap();
    let stream = UnixStream::connect(state.join(local::SOCKET_FILE))
        .await
        .unwrap();
    let (read, write) = byte_stream(stream);
    connect(read, write, &Identity::generate(), server)
        .await
        .unwrap()
}

async fn recv(stream: &mut adroit_link::Stream) -> Result<Option<Vec<u8>>, Error> {
    tokio::time::timeout(Duration::from_secs(5), stream.recv())
        .await
        .expect("an answer in time")
}

#[tokio::test]
async fn a_client_of_this_user_reaches_a_running_session_with_no_pairing() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    tokio::spawn(serve(state.clone()));
    start_host(&state.join("sessions"), "s1");
    wait_for(&state.join("sessions").join("s1.sock")).await;

    let connection = link(&state).await;
    let mut stream = connection.open("session/s1").unwrap();
    stream
        .send(serde_json::to_vec(&SessionRequest::Subscribe { from: 1 }).unwrap())
        .await
        .unwrap();

    let hello: SessionReply =
        serde_json::from_slice(&recv(&mut stream).await.unwrap().unwrap()).unwrap();
    assert!(matches!(hello, SessionReply::Hello { .. }));
}

#[tokio::test]
async fn a_stream_for_a_session_that_is_not_running_is_reset() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    tokio::spawn(serve(state.clone()));

    let connection = link(&state).await;
    let mut stream = connection.open("session/gone").unwrap();

    assert!(matches!(recv(&mut stream).await, Err(Error::Reset(_))));
}

#[tokio::test]
async fn a_stream_the_server_does_not_serve_is_reset() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    tokio::spawn(serve(state.clone()));

    let connection = link(&state).await;
    let mut stream = connection.open("nonsense").unwrap();

    assert!(matches!(recv(&mut stream).await, Err(Error::Reset(_))));
}

#[cfg(unix)]
#[tokio::test]
async fn the_state_folder_is_this_user_s_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    tokio::spawn(serve(state.clone()));
    wait_for(&state.join(local::SOCKET_FILE)).await;

    let mode = std::fs::metadata(&state).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}
