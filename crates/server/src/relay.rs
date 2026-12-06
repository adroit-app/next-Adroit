//! A client's session stream, carried to the session's host.
//!
//! A link stream carries whole messages and a session host's socket carries
//! lines, one envelope each; the relay turns one into the other and reads
//! neither. What a client may ask of a session is the session host's to
//! decide, so the relay stays a pipe.

use std::io;
use std::path::{Path, PathBuf};

use adroit_link::Stream;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

/// The socket of the session a stream named `session/<id>` is for, among
/// the session hosts' sockets in `dir`; `None` for any other stream, and for
/// an id that could name a path outside `dir`.
pub fn socket_for(dir: &Path, name: &str) -> Option<PathBuf> {
    let id = name.strip_prefix("session/")?;
    let plain = !id.is_empty() && id != "." && id != ".." && !id.contains(['/', '\\', '\0']);
    plain.then(|| dir.join(format!("{id}.sock")))
}

/// Carries `stream` to the session host listening on `socket` and back,
/// until the host ends it or the client resets it. A client that ends its
/// side is still sent what the host answers. A session with no host listening resets the stream.
pub async fn relay(stream: Stream, socket: &Path) -> io::Result<()> {
    let host = match UnixStream::connect(socket).await {
        Ok(host) => host,
        Err(e) => {
            stream.reset("the session is not running");
            return Err(e);
        }
    };
    let (from_host, mut to_host) = host.into_split();
    let (to_client, mut from_client) = stream.split();

    let up = async {
        while let Some(mut message) = from_client.recv().await.map_err(io::Error::other)? {
            // A newline would end the line early and let the rest be read as
            // a second request the client never framed.
            if message.contains(&b'\n') {
                to_client.reset("a message holds a newline");
                return Err(io::Error::other("a message holds a newline"));
            }
            message.push(b'\n');
            to_host.write_all(&message).await?;
        }
        to_host.shutdown().await
    };
    let down = async {
        let mut lines = BufReader::new(from_host).lines();
        while let Some(line) = lines.next_line().await? {
            to_client.send(line).await.map_err(io::Error::other)?;
        }
        to_client.finish();
        Ok::<_, io::Error>(())
    };
    tokio::pin!(up, down);
    tokio::select! {
        result = &mut up => {
            result?;
            down.await
        }
        result = &mut down => result,
    }
}
