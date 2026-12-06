//! Fixed vectors for the wire format in `docs/spec/link.md`, made with keys
//! and ephemeral keys chosen in advance so that another implementation can
//! check itself against the same bytes.
//!
//! `ADROIT_LINK_WRITE_VECTORS=1 cargo test` writes the vectors afresh; any
//! other run checks this implementation against them.

use std::path::PathBuf;

use adroit_link::{Fingerprint, Frame, PATTERN, PROLOGUE, Want, WireWrite, byte_stream};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

fn vector(name: &str, made: Value) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name);
    if std::env::var_os("ADROIT_LINK_WRITE_VECTORS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut text = serde_json::to_string_pretty(&made).unwrap();
        text.push('\n');
        std::fs::write(&path, text).unwrap();
        return;
    }
    let kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(made, kept, "{name} no longer matches its vector");
}

fn key(byte: u8) -> [u8; 32] {
    let mut key = [byte; 32];
    // A valid X25519 private key whatever the byte.
    key[0] &= 248;
    key[31] &= 127;
    key[31] |= 64;
    key
}

#[test]
fn the_handshake_writes_what_the_spec_says() {
    let (client_static, server_static) = (key(1), key(2));
    let (client_ephemeral, server_ephemeral) = (key(3), key(4));
    let params = || PATTERN.parse().unwrap();
    let mut client = snow::Builder::new(params())
        .local_private_key(&client_static)
        .unwrap()
        .prologue(PROLOGUE)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&client_ephemeral)
        .build_initiator()
        .unwrap();
    let mut server = snow::Builder::new(params())
        .local_private_key(&server_static)
        .unwrap()
        .prologue(PROLOGUE)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&server_ephemeral)
        .build_responder()
        .unwrap();
    let mut buffer = vec![0; 65535];
    let mut payload = vec![0; 65535];
    let mut messages = Vec::new();

    let n = client.write_message(&[], &mut buffer).unwrap();
    server.read_message(&buffer[..n], &mut payload).unwrap();
    messages.push(hex::encode(&buffer[..n]));

    let n = server.write_message(&[], &mut buffer).unwrap();
    client.read_message(&buffer[..n], &mut payload).unwrap();
    messages.push(hex::encode(&buffer[..n]));

    let want = serde_json::to_vec(&Want::Link).unwrap();
    assert_eq!(want, br#"{"want":"link"}"#);
    let n = client.write_message(&want, &mut buffer).unwrap();
    let read = server.read_message(&buffer[..n], &mut payload).unwrap();
    assert_eq!(&payload[..read], want);
    messages.push(hex::encode(&buffer[..n]));

    let client_public = server.get_remote_static().unwrap().to_vec();
    let server_public = client.get_remote_static().unwrap().to_vec();
    let hash = hex::encode(client.get_handshake_hash());
    assert_eq!(hash, hex::encode(server.get_handshake_hash()));
    let mut client = client.into_transport_mode().unwrap();
    let mut server = server.into_transport_mode().unwrap();

    let admission = [1u8];
    let n = server.write_message(&admission, &mut buffer).unwrap();
    let admitted = hex::encode(&buffer[..n]);
    let open = Frame::Open {
        id: 1,
        name: "control".into(),
    }
    .encode();
    let n = client.write_message(&open, &mut buffer).unwrap();
    let opened = hex::encode(&buffer[..n]);

    vector(
        "handshake.json",
        json!({
            "pattern": PATTERN,
            "prologue": String::from_utf8(PROLOGUE.to_vec()).unwrap(),
            "client_static_private": hex::encode(client_static),
            "client_static_public": hex::encode(&client_public),
            "client_fingerprint": Fingerprint::of(&client_public).to_string(),
            "client_ephemeral_private": hex::encode(client_ephemeral),
            "server_static_private": hex::encode(server_static),
            "server_static_public": hex::encode(&server_public),
            "server_fingerprint": Fingerprint::of(&server_public).to_string(),
            "server_ephemeral_private": hex::encode(server_ephemeral),
            "handshake": messages,
            "handshake_hash": hash,
            "after": [
                { "from": "server", "plain": hex::encode(admission), "wire": admitted },
                { "from": "client", "plain": hex::encode(&open), "wire": opened },
            ],
        }),
    );
}

#[test]
fn every_frame_is_written_as_the_spec_says() {
    let frames = [
        (
            "open",
            Frame::Open {
                id: 1,
                name: "session/0a1b".into(),
            },
        ),
        (
            "data, last fragment",
            Frame::Data {
                id: 1,
                last: true,
                bytes: br#"{"op":"subscribe","from":1}"#.to_vec(),
            },
        ),
        (
            "data, more to come",
            Frame::Data {
                id: 2,
                last: false,
                bytes: vec![0xff; 3],
            },
        ),
        ("end", Frame::End { id: 3 }),
        (
            "reset",
            Frame::Reset {
                id: 4,
                reason: "no such session".into(),
            },
        ),
        (
            "credit",
            Frame::Credit {
                id: 5,
                credit: 1 << 20,
            },
        ),
    ];
    let mut written = Vec::new();
    for (name, frame) in frames {
        let bytes = frame.encode();
        assert_eq!(Frame::decode(&bytes).unwrap(), frame);
        written.push(json!({ "frame": name, "bytes": hex::encode(bytes) }));
    }
    vector("frames.json", Value::Array(written));
}

#[tokio::test]
async fn a_byte_stream_writes_each_message_after_its_length() {
    let messages: [&[u8]; 3] = [b"", b"\x01", &[0xab; 300]];
    let (near, mut far) = tokio::io::duplex(4096);
    let (_, mut write) = byte_stream(near);
    for message in messages {
        write.send(message).await.unwrap();
    }
    drop(write);
    let mut bytes = Vec::new();
    far.read_to_end(&mut bytes).await.unwrap();
    vector(
        "byte_stream.json",
        json!({
            "messages": messages.iter().map(hex::encode).collect::<Vec<_>>(),
            "stream": hex::encode(bytes),
        }),
    );
}
