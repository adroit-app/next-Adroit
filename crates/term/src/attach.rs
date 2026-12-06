use std::collections::VecDeque;

use felis_client_core::Connection;
use felis_protocol::MessageKind;
use felis_protocol::codec::{self, WireCodec};
use felis_protocol::frame::{self, Frame};
use felis_protocol::messages::{InputMsg, SessionInfo, SessionToClientMsg, SessionToDaemonMsg};
use felis_transport::local::{ReadHalf, WriteHalf};
use felis_transport::{FrameReader, FrameWriter};

use crate::error::{Error, Result};

/// A terminal attached to: its screen, and its keys.
pub struct Attached {
    pub screen: Screen,
    pub keys: Keys,
}

/// What an attached terminal sends, a felis frame at a time.
pub struct Screen {
    /// Frames already read, to be passed on before any still to come.
    read: VecDeque<Vec<u8>>,
    reader: FrameReader<ReadHalf>,
}

/// Where keys and sizes for an attached terminal go.
pub struct Keys {
    writer: FrameWriter<WriteHalf>,
}

impl Attached {
    pub(crate) fn new(info: SessionInfo, connection: Connection) -> Self {
        let (reader, writer, _, pending) = connection.into_parts();
        // The attach's own answer leads, so a window learns the terminal's
        // size before its screen; felis read it to match it to the request.
        let mut read = VecDeque::from([encoded(&SessionToClientMsg::Attached { info })]);
        read.extend(pending.iter().map(|f| framed(f.kind, &f.body)));
        Self {
            screen: Screen { read, reader },
            keys: Keys { writer },
        }
    }
}

impl Screen {
    /// The next frame the terminal sends, as felis writes it on its socket;
    /// `None` once the host hangs up.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        if let Some(frame) = self.read.pop_front() {
            return Ok(Some(frame));
        }
        Ok(self
            .reader
            .next_frame()
            .await?
            .map(|f| framed(f.kind, &f.body)))
    }
}

impl Keys {
    /// Sends the terminal one input frame from a window; anything else is
    /// refused, and nothing is sent.
    pub async fn send(&mut self, message: &[u8]) -> Result<()> {
        let input = input_of(message)?;
        // Encoded again rather than passed on: what reaches the host is then
        // always a message felis checked, whatever the window sent.
        self.writer.send(&input).await?;
        Ok(())
    }

    /// Leaves the terminal running, with this window no longer on it.
    pub async fn detach(mut self) -> Result<()> {
        self.writer.send(&SessionToDaemonMsg::Detach).await?;
        Ok(())
    }
}

/// The input a window's message holds: exactly one felis frame of the input
/// family. Only input is taken from a window, so it can neither attach the
/// connection elsewhere nor ask the host anything.
pub fn input_of(message: &[u8]) -> Result<InputMsg> {
    let not_input = |why: &str| Error::NotInput(why.to_string());
    let (frame, used) = frame::decode(message).map_err(|e| not_input(&e.to_string()))?;
    if used != message.len() {
        return Err(not_input("more than one frame"));
    }
    if frame.kind != MessageKind::Input.as_u16() {
        return Err(not_input(&format!("a frame of kind {}", frame.kind)));
    }
    codec::decode::<InputMsg>(frame.body).map_err(|e| not_input(&e.to_string()))
}

fn encoded<M: WireCodec>(msg: &M) -> Vec<u8> {
    framed(M::KIND.as_u16(), &codec::encode(msg))
}

/// A frame as felis writes it on its socket.
fn framed(kind: u16, body: &[u8]) -> Vec<u8> {
    // A frame the host sent fits in a frame.
    Frame { kind, body }.encode().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use felis_protocol::messages::RequestedDims;

    use super::*;

    #[test]
    fn a_frame_of_input_is_taken_as_it_was_written() {
        let keys = InputMsg::KeyBytes(b"ls\r".to_vec());
        let resize = InputMsg::Resize {
            dims: RequestedDims {
                rows: 40,
                cols: 120,
                pixel_w: 0,
                pixel_h: 0,
            },
        };

        for input in [keys, resize] {
            assert_eq!(input_of(&encoded(&input)).unwrap(), input);
        }
    }

    #[test]
    fn a_frame_of_any_other_family_is_refused() {
        let detach = encoded(&SessionToDaemonMsg::Detach);

        assert!(matches!(input_of(&detach), Err(Error::NotInput(_))));
    }

    #[test]
    fn two_frames_in_one_message_are_refused() {
        let mut two = encoded(&InputMsg::KeyBytes(b"a".to_vec()));
        two.extend(encoded(&InputMsg::KeyBytes(b"b".to_vec())));

        assert!(matches!(input_of(&two), Err(Error::NotInput(_))));
    }

    #[test]
    fn a_message_that_is_not_a_whole_frame_is_refused() {
        let whole = encoded(&InputMsg::KeyBytes(b"a".to_vec()));

        for broken in [
            &b""[..],
            &whole[..whole.len() - 1],
            &[1, 0, 0, 0, 1, 0, 0xff],
        ] {
            assert!(
                matches!(input_of(broken), Err(Error::NotInput(_))),
                "{broken:?}"
            );
        }
    }
}
