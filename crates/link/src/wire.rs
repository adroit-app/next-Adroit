//! The transports a link runs over, each as a way to send and receive whole
//! messages: a byte stream (a Unix socket, a named pipe, TCP) writes each
//! one after its length, and a WebSocket sends each as one binary message.

use std::future::Future;
use std::io;

#[cfg(feature = "native")]
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};
#[cfg(feature = "native")]
use tokio_tungstenite::WebSocketStream;
#[cfg(feature = "native")]
use tokio_tungstenite::tungstenite::Message;

/// The longest message Noise sends, and so the longest a transport carries.
pub const MAX_WIRE: usize = 65535;

pub trait WireRead: Send + 'static {
    /// The next message, or `None` once the other side has closed.
    fn recv(&mut self) -> impl Future<Output = io::Result<Option<Vec<u8>>>> + Send;
}

pub trait WireWrite: Send + 'static {
    fn send(&mut self, message: &[u8]) -> impl Future<Output = io::Result<()>> + Send;
    fn close(&mut self) -> impl Future<Output = io::Result<()>> + Send;
}

/// Reads a byte stream's messages, each after its length as two bytes, most
/// significant first.
pub struct StreamRead<R>(R);

/// Writes a byte stream's messages, each after its length.
pub struct StreamWrite<W>(W);

/// The halves of a byte stream, as a link's transport.
pub fn byte_stream<S>(stream: S) -> (StreamRead<ReadHalf<S>>, StreamWrite<WriteHalf<S>>)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (read, write) = tokio::io::split(stream);
    (StreamRead(read), StreamWrite(write))
}

impl<R: AsyncRead + Unpin + Send + 'static> WireRead for StreamRead<R> {
    async fn recv(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut length = [0; 2];
        match self.0.read_exact(&mut length).await {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(error),
        }
        let mut message = vec![0; usize::from(u16::from_be_bytes(length))];
        self.0.read_exact(&mut message).await?;
        Ok(Some(message))
    }
}

impl<W: AsyncWrite + Unpin + Send + 'static> WireWrite for StreamWrite<W> {
    async fn send(&mut self, message: &[u8]) -> io::Result<()> {
        let length = u16::try_from(message.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "message too long"))?;
        let mut frame = Vec::with_capacity(2 + message.len());
        frame.extend_from_slice(&length.to_be_bytes());
        frame.extend_from_slice(message);
        self.0.write_all(&frame).await?;
        self.0.flush().await
    }

    async fn close(&mut self) -> io::Result<()> {
        self.0.shutdown().await
    }
}

#[cfg(feature = "native")]
type Ws<S> = WebSocketStream<S>;

#[cfg(feature = "native")]
/// Reads a WebSocket's binary messages.
pub struct WebSocketRead<S>(futures_util::stream::SplitStream<Ws<S>>);

#[cfg(feature = "native")]
/// Writes a WebSocket's binary messages.
pub struct WebSocketWrite<S>(futures_util::stream::SplitSink<Ws<S>, Message>);

#[cfg(feature = "native")]
/// The halves of a WebSocket whose handshake is done, as a link's transport.
pub fn web_socket<S>(socket: Ws<S>) -> (WebSocketRead<S>, WebSocketWrite<S>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (write, read) = socket.split();
    (WebSocketRead(read), WebSocketWrite(write))
}

#[cfg(feature = "native")]
fn ws_error(error: tokio_tungstenite::tungstenite::Error) -> io::Error {
    io::Error::other(error)
}

#[cfg(feature = "native")]
impl<S: AsyncRead + AsyncWrite + Unpin + Send + 'static> WireRead for WebSocketRead<S> {
    async fn recv(&mut self) -> io::Result<Option<Vec<u8>>> {
        loop {
            match self.0.next().await {
                None | Some(Ok(Message::Close(_))) => return Ok(None),
                Some(Ok(Message::Binary(bytes))) => {
                    if bytes.len() > MAX_WIRE {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "message too long",
                        ));
                    }
                    return Ok(Some(bytes.to_vec()));
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => continue,
                Some(Ok(Message::Text(_))) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "a link speaks binary messages only",
                    ));
                }
                Some(Err(error)) => return Err(ws_error(error)),
            }
        }
    }
}

#[cfg(feature = "native")]
impl<S: AsyncRead + AsyncWrite + Unpin + Send + 'static> WireWrite for WebSocketWrite<S> {
    async fn send(&mut self, message: &[u8]) -> io::Result<()> {
        self.0
            .send(Message::Binary(message.to_vec().into()))
            .await
            .map_err(ws_error)
    }

    async fn close(&mut self) -> io::Result<()> {
        self.0.close().await.map_err(ws_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_byte_stream_carries_whole_messages_and_ends_with_none() {
        let (a, b) = tokio::io::duplex(1024);
        let (_, mut write) = byte_stream(a);
        let (mut read, _) = byte_stream(b);
        write.send(b"hello").await.unwrap();
        write.send(b"").await.unwrap();
        write.close().await.unwrap();
        assert_eq!(read.recv().await.unwrap().unwrap(), b"hello");
        assert_eq!(read.recv().await.unwrap().unwrap(), b"");
        drop(write);
        assert_eq!(read.recv().await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_byte_stream_writes_the_length_before_the_message() {
        let (a, mut b) = tokio::io::duplex(1024);
        let (_, mut write) = byte_stream(a);
        write.send(&[7, 8, 9]).await.unwrap();
        let mut bytes = [0; 5];
        b.read_exact(&mut bytes).await.unwrap();
        assert_eq!(bytes, [0, 3, 7, 8, 9]);
    }

    #[tokio::test]
    async fn a_message_longer_than_noise_sends_is_refused() {
        let (a, _b) = tokio::io::duplex(1024);
        let (_, mut write) = byte_stream(a);
        assert!(write.send(&vec![0; MAX_WIRE + 1]).await.is_err());
    }
}
