//! The adroit-next program as it is run: a session host and the server as
//! two processes, reached by a client of this user.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use adroit_link::{Identity, byte_stream, connect, local};
use adroit_protocol::session::{SessionReply, SessionRequest};
use tokio::net::UnixStream;

/// A child process killed when the test ends, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn adroit_next(args: &[&str]) -> Running {
    Running(
        Command::new(env!("CARGO_BIN_EXE_adroit-next"))
            .args(args)
            .spawn()
            .unwrap(),
    )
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

#[tokio::test]
async fn a_client_reaches_a_session_host_through_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let sessions = state.join("sessions");
    let agent: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "session-host",
        "tests",
        "fake-agent.pl",
    ]
    .iter()
    .collect();
    let _server = adroit_next(&["serve", "--state", state.to_str().unwrap()]);
    wait_for(&state.join(local::SOCKET_FILE)).await;
    let socket = sessions.join("s1.sock");
    let _host = adroit_next(&[
        "session-host",
        "--socket",
        socket.to_str().unwrap(),
        "--log",
        sessions.join("s1.jsonl").to_str().unwrap(),
        "--acp-sdk",
        "test",
        "--",
        "perl",
        agent.to_str().unwrap(),
    ]);
    wait_for(&socket).await;

    let stream = UnixStream::connect(state.join(local::SOCKET_FILE))
        .await
        .unwrap();
    let (read, write) = byte_stream(stream);
    let server = local::server_in(&state).unwrap();
    let connection = connect(read, write, &Identity::generate(), server)
        .await
        .unwrap();
    let mut stream = connection.open("session/s1").unwrap();
    stream
        .send(serde_json::to_vec(&SessionRequest::Subscribe { from: 1 }).unwrap())
        .await
        .unwrap();
    let message = tokio::time::timeout(Duration::from_secs(5), stream.recv())
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    let SessionReply::Hello { acp } = serde_json::from_slice(&message).unwrap() else {
        panic!("expected hello");
    };
    assert_eq!((acp.protocol, acp.sdk.as_str()), (2, "test"));
}
