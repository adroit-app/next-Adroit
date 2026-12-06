//! The Noise handshake a link starts with, and the channel it leaves: both
//! sides learn each other's static key, and every message after it is
//! encrypted and authenticated.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Error, Fingerprint, Identity, MAX_WIRE, WireRead, WireWrite};

/// Both static keys are sent, encrypted, during the handshake, so neither
/// side needs the other's key beforehand: the client checks the server's
/// against the one it paired with, and the server decides after the
/// handshake whether it knows the client's.
pub const PATTERN: &str = "Noise_XX_25519_ChaChaPoly_SHA256";

/// What both sides mix into the handshake, so a handshake of another
/// protocol, or another version of this one, never completes.
pub const PROLOGUE: &[u8] = b"adroit-link/1";

/// The longest message an encrypted message carries.
pub const MAX_PLAIN: usize = MAX_WIRE - TAG;

const TAG: usize = 16;

/// How long a handshake may take before it is given up.
pub const HANDSHAKE: Duration = Duration::from_secs(10);

/// What a client asks of the server, in the handshake's last message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "want")]
pub enum Want {
    /// The server's streams, for a client whose key the server knows.
    Link,
    /// To pair with a code, for a client the server does not know yet.
    Pair,
}

/// One direction of an encrypted channel.
pub struct SecureRead<R> {
    wire: R,
    state: Arc<Mutex<snow::TransportState>>,
}

pub struct SecureWrite<W> {
    wire: W,
    state: Arc<Mutex<snow::TransportState>>,
}

/// A completed handshake.
pub struct Secure<R, W> {
    pub read: SecureRead<R>,
    pub write: SecureWrite<W>,
    /// The other side's key.
    pub remote: Fingerprint,
    /// A value both sides share and nobody else can know, which pairing
    /// binds its proof to.
    pub hash: [u8; 32],
}

impl<R: WireRead> SecureRead<R> {
    pub async fn recv(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let Some(message) = self.wire.recv().await? else {
            return Ok(None);
        };
        let mut plain = vec![0; message.len()];
        let length = self
            .state
            .lock()
            .unwrap()
            .read_message(&message, &mut plain)
            .map_err(|_| Error::Protocol("a message failed to decrypt"))?;
        plain.truncate(length);
        Ok(Some(plain))
    }
}

impl<W: WireWrite> SecureWrite<W> {
    pub async fn send(&mut self, plain: &[u8]) -> Result<(), Error> {
        if plain.len() > MAX_PLAIN {
            return Err(Error::TooLarge);
        }
        let mut message = vec![0; plain.len() + TAG];
        let length = self
            .state
            .lock()
            .unwrap()
            .write_message(plain, &mut message)
            .map_err(|_| Error::Protocol("a message failed to encrypt"))?;
        self.wire.send(&message[..length]).await?;
        Ok(())
    }

    pub async fn close(&mut self) -> Result<(), Error> {
        self.wire.close().await?;
        Ok(())
    }
}

fn builder(identity: &Identity) -> Result<snow::Builder<'_>, Error> {
    snow::Builder::new(PATTERN.parse().expect("a valid pattern"))
        .local_private_key(identity.private())
        .and_then(|builder| builder.prologue(PROLOGUE))
        .map_err(|_| Error::Protocol("the handshake could not be set up"))
}

/// Starts a handshake as the client, refusing a server whose key is not
/// `server` when one is given.
pub async fn initiate<R: WireRead, W: WireWrite>(
    mut read: R,
    mut write: W,
    identity: &Identity,
    server: Option<Fingerprint>,
    want: Want,
) -> Result<Secure<R, W>, Error> {
    let run = async {
        let mut state = builder(identity)?
            .build_initiator()
            .map_err(|_| Error::Protocol("the handshake could not be set up"))?;
        let mut buffer = vec![0; MAX_WIRE];
        let length = state.write_message(&[], &mut buffer).map_err(handshake)?;
        write.send(&buffer[..length]).await?;
        let message = read.recv().await?.ok_or(Error::Closed)?;
        state
            .read_message(&message, &mut buffer)
            .map_err(handshake)?;
        let remote = remote(&state)?;
        if let Some(expected) = server
            && expected != remote
        {
            return Err(Error::Stranger {
                expected,
                found: remote,
            });
        }
        let hello = serde_json::to_vec(&want).expect("a want serializes");
        let length = state
            .write_message(&hello, &mut buffer)
            .map_err(handshake)?;
        write.send(&buffer[..length]).await?;
        Ok::<_, Error>((state, remote))
    };
    let (state, remote) = crate::rt::timeout(HANDSHAKE, run)
        .await
        .map_err(|_| Error::Timeout)??;
    finish(read, write, state, remote)
}

/// Answers a handshake as the server, returning what the client wants.
pub async fn respond<R: WireRead, W: WireWrite>(
    mut read: R,
    mut write: W,
    identity: &Identity,
) -> Result<(Secure<R, W>, Want), Error> {
    let run = async {
        let mut state = builder(identity)?
            .build_responder()
            .map_err(|_| Error::Protocol("the handshake could not be set up"))?;
        let mut buffer = vec![0; MAX_WIRE];
        let message = read.recv().await?.ok_or(Error::Closed)?;
        state
            .read_message(&message, &mut buffer)
            .map_err(handshake)?;
        let length = state.write_message(&[], &mut buffer).map_err(handshake)?;
        write.send(&buffer[..length]).await?;
        let message = read.recv().await?.ok_or(Error::Closed)?;
        let length = state
            .read_message(&message, &mut buffer)
            .map_err(handshake)?;
        let want: Want = serde_json::from_slice(&buffer[..length])
            .map_err(|_| Error::Protocol("the client's hello did not read"))?;
        let remote = remote(&state)?;
        Ok::<_, Error>((state, remote, want))
    };
    let (state, remote, want) = crate::rt::timeout(HANDSHAKE, run)
        .await
        .map_err(|_| Error::Timeout)??;
    Ok((finish(read, write, state, remote)?, want))
}

fn handshake(_: snow::Error) -> Error {
    Error::Protocol("the handshake failed")
}

fn remote(state: &snow::HandshakeState) -> Result<Fingerprint, Error> {
    state
        .get_remote_static()
        .map(Fingerprint::of)
        .ok_or(Error::Protocol("the peer sent no key"))
}

fn finish<R, W>(
    read: R,
    write: W,
    state: snow::HandshakeState,
    remote: Fingerprint,
) -> Result<Secure<R, W>, Error> {
    let hash: [u8; 32] = state
        .get_handshake_hash()
        .try_into()
        .map_err(|_| Error::Protocol("the handshake hash is not 32 bytes"))?;
    let state = Arc::new(Mutex::new(
        state
            .into_transport_mode()
            .map_err(|_| Error::Protocol("the handshake did not finish"))?,
    ));
    Ok(Secure {
        read: SecureRead {
            wire: read,
            state: state.clone(),
        },
        write: SecureWrite { wire: write, state },
        remote,
        hash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::byte_stream;

    #[tokio::test]
    async fn both_sides_learn_each_others_key_and_share_the_hash() {
        let client = Identity::generate();
        let server = Identity::generate();
        let (a, b) = tokio::io::duplex(1 << 16);
        let (ar, aw) = byte_stream(a);
        let (br, bw) = byte_stream(b);
        let (secure_client, served) = tokio::join!(
            initiate(ar, aw, &client, Some(server.fingerprint()), Want::Link),
            respond(br, bw, &server),
        );
        let mut secure_client = secure_client.unwrap();
        let (mut secure_server, want) = served.unwrap();
        assert_eq!(want, Want::Link);
        assert_eq!(secure_client.remote, server.fingerprint());
        assert_eq!(secure_server.remote, client.fingerprint());
        assert_eq!(secure_client.hash, secure_server.hash);

        secure_client.write.send(b"over").await.unwrap();
        assert_eq!(secure_server.read.recv().await.unwrap().unwrap(), b"over");
        secure_server.write.send(b"back").await.unwrap();
        assert_eq!(secure_client.read.recv().await.unwrap().unwrap(), b"back");
    }

    #[tokio::test]
    async fn a_client_refuses_a_server_whose_key_it_did_not_pair_with() {
        let client = Identity::generate();
        let server = Identity::generate();
        let expected = Identity::generate().fingerprint();
        let (a, b) = tokio::io::duplex(1 << 16);
        let (ar, aw) = byte_stream(a);
        let (br, bw) = byte_stream(b);
        let (result, _) = tokio::join!(
            initiate(ar, aw, &client, Some(expected), Want::Link),
            respond(br, bw, &server),
        );
        assert!(matches!(
            result,
            Err(Error::Stranger { expected: e, found }) if e == expected && found == server.fingerprint()
        ));
    }

    #[tokio::test]
    async fn a_message_altered_on_the_way_fails_to_decrypt() {
        let client = Identity::generate();
        let server = Identity::generate();
        let (a, b) = tokio::io::duplex(1 << 16);
        let (ar, aw) = byte_stream(a);
        let (br, bw) = byte_stream(b);
        let (secure_client, served) = tokio::join!(
            initiate(ar, aw, &client, None, Want::Pair),
            respond(br, bw, &server),
        );
        let mut secure_client = secure_client.unwrap();
        let (mut secure_server, want) = served.unwrap();
        assert_eq!(want, Want::Pair);
        // Encrypt one message, then deliver it with one bit flipped.
        let mut plain = vec![0; 64];
        let length = secure_client
            .write
            .state
            .lock()
            .unwrap()
            .write_message(b"hello", &mut plain)
            .unwrap();
        plain[0] ^= 1;
        secure_client
            .write
            .wire
            .send(&plain[..length])
            .await
            .unwrap();
        assert!(matches!(
            secure_server.read.recv().await,
            Err(Error::Protocol(_))
        ));
    }
}
