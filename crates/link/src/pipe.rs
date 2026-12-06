//! A stream as bytes, for what speaks a byte protocol of its own, such as a
//! connection to the terminal host: the bytes written go out as stream
//! messages, and the messages that arrive are read as bytes.

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

use crate::Stream;

/// The most bytes one stream message carries.
pub const CHUNK: usize = 64 * 1024;

/// `stream` as a byte stream. Ending either side ends the other: the end of
/// what is written finishes the stream, and the stream's end is read as the
/// end of the bytes.
pub fn pipe(stream: Stream) -> DuplexStream {
    let (near, far) = tokio::io::duplex(CHUNK);
    let (mut far_read, mut far_write) = tokio::io::split(far);
    let (sender, mut receiver) = stream.split();
    crate::rt::spawn(async move {
        let mut buffer = vec![0; CHUNK];
        loop {
            match far_read.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if sender.send(&buffer[..n]).await.is_err() {
                        break;
                    }
                }
            }
        }
        sender.finish();
    });
    crate::rt::spawn(async move {
        while let Ok(Some(bytes)) = receiver.recv().await {
            if far_write.write_all(&bytes).await.is_err() {
                return;
            }
        }
        let _ = far_write.shutdown().await;
    });
    near
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Connection, Identity, Role, Want, byte_stream, initiate, respond};

    #[tokio::test]
    async fn bytes_written_on_one_side_are_read_on_the_other_until_the_end() {
        let client = Identity::generate();
        let server = Identity::generate();
        let (a, b) = tokio::io::duplex(1 << 20);
        let (ar, aw) = byte_stream(a);
        let (br, bw) = byte_stream(b);
        let (secure_client, served) = tokio::join!(
            initiate(ar, aw, &client, Some(server.fingerprint()), Want::Link),
            respond(br, bw, &server),
        );
        let client = Connection::new(secure_client.unwrap(), Role::Client);
        let mut server = Connection::new(served.unwrap().0, Role::Server);

        let mut ours = pipe(client.open("terminal/main").unwrap());
        let long: Vec<u8> = (0..200_000u32).map(|n| n as u8).collect();
        ours.write_all(&long).await.unwrap();
        ours.shutdown().await.unwrap();

        let mut theirs = pipe(server.accept().await.unwrap());
        let mut read = Vec::new();
        theirs.read_to_end(&mut read).await.unwrap();
        assert_eq!(read, long);

        theirs.write_all(b"back").await.unwrap();
        drop(theirs);
        let mut answer = Vec::new();
        ours.read_to_end(&mut answer).await.unwrap();
        assert_eq!(answer, b"back");
    }
}
