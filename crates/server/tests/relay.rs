//! A client linked over Adroit Link reaching a session host through the
//! server's relay.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use adroit_link::{Accepted, Identity, Origin, PeerFile, Server, byte_stream, connect};
use adroit_protocol::session::{AcpRevision, SessionReply, SessionRequest};
use adroit_server::relay::{relay, socket_for};
use adroit_session_host::run::{Config, run};
use serde_json::json;

fn host(dir: &Path) -> PathBuf {
    let agent: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "session-host",
        "tests",
        "fake-agent.pl",
    ]
    .iter()
    .collect();
    let socket = dir.join("s1.sock");
    tokio::spawn(run(Config {
        socket: socket.clone(),
        log: dir.join("s1.jsonl"),
        cap: u64::MAX,
        agent: vec!["perl".into(), agent.display().to_string()],
        cwd: None,
        acp: AcpRevision {
            protocol: 2,
            sdk: "test".into(),
        },
    }));
    socket
}

async fn reply(stream: &mut adroit_link::Stream) -> SessionReply {
    let message = tokio::time::timeout(Duration::from_secs(5), stream.recv())
        .await
        .expect("a reply in time")
        .unwrap()
        .expect("the stream stays open");
    serde_json::from_slice(&message).unwrap()
}

#[tokio::test]
async fn a_linked_client_subscribes_and_prompts_a_session_through_the_relay() {
    let dir = tempfile::tempdir().unwrap();
    host(dir.path());
    let peers = Arc::new(PeerFile::open(dir.path().join("peers.json")).unwrap());
    let server = Server::new(Identity::generate(), peers);
    let known = server.identity().fingerprint();
    let (near, far) = tokio::io::duplex(1 << 16);
    let sessions = dir.path().to_path_buf();
    tokio::spawn(async move {
        let (read, write) = byte_stream(far);
        let Ok(Accepted::Link(mut connection)) = server.accept(read, write, Origin::SameUser).await
        else {
            panic!("not admitted");
        };
        let stream = connection.accept().await.unwrap();
        let socket = socket_for(&sessions, stream.name()).unwrap();
        // The host may still be starting; the relay is tried until it listens.
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        relay(stream, &socket).await.unwrap();
    });
    let (read, write) = byte_stream(near);
    let connection = connect(read, write, &Identity::generate(), known)
        .await
        .unwrap();
    let mut stream = connection.open("session/s1").unwrap();

    let send = |request: SessionRequest| serde_json::to_vec(&request).unwrap();
    stream
        .send(send(SessionRequest::Subscribe { from: 1 }))
        .await
        .unwrap();
    assert!(matches!(
        reply(&mut stream).await,
        SessionReply::Hello { .. }
    ));
    assert_eq!(reply(&mut stream).await, SessionReply::CaughtUp { last: 0 });
    stream
        .send(send(SessionRequest::Acp {
            acp: json!({"jsonrpc": "2.0", "id": 1, "method": "session/prompt", "params": {}}),
        }))
        .await
        .unwrap();

    let SessionReply::Entry(entry) = reply(&mut stream).await else {
        panic!("expected the prompt as an entry");
    };
    assert_eq!(entry.acp["method"], "session/prompt");
}

#[test]
fn a_session_stream_names_the_socket_of_its_session() {
    let dir = Path::new("/run/adroit-next/sessions");

    assert_eq!(
        socket_for(dir, "session/01abc"),
        Some(dir.join("01abc.sock"))
    );
}

#[test]
fn a_stream_that_names_no_session_or_climbs_out_names_no_socket() {
    let dir = Path::new("/run/adroit-next/sessions");

    for name in [
        "terminal/1",
        "session/",
        "session/../keys",
        "session/a/b",
        "session/..",
        "session/.",
        "session/a\0b",
    ] {
        assert_eq!(socket_for(dir, name), None, "{name}");
    }
}
