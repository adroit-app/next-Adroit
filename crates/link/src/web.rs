//! The browser's WebSocket as a link's transport. The socket stays in the
//! browser's own task; what it receives and what is to be sent cross to the
//! link through channels, so the transport is as any other.

use std::io;

use tokio::sync::{mpsc, oneshot};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, MessageEvent, WebSocket};

use crate::{MAX_WIRE, WireRead, WireWrite};

/// Reads the browser WebSocket's binary messages.
pub struct BrowserRead(mpsc::UnboundedReceiver<Vec<u8>>);

/// Writes the browser WebSocket's binary messages.
pub struct BrowserWrite(mpsc::UnboundedSender<Option<Vec<u8>>>);

/// A WebSocket to `url`, opened, as a link's transport.
pub async fn browser_web_socket(url: &str) -> io::Result<(BrowserRead, BrowserWrite)> {
    let socket = WebSocket::new(url).map_err(|error| io::Error::other(format!("{error:?}")))?;
    socket.set_binary_type(BinaryType::Arraybuffer);

    let (received, read) = mpsc::unbounded_channel::<Vec<u8>>();
    let (opened, open) = oneshot::channel::<bool>();
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Some(opened)));
    let received = std::rc::Rc::new(std::cell::RefCell::new(Some(received)));

    let on_message = {
        let received = received.clone();
        Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let mut received = received.borrow_mut();
            // A text message, or one too long, breaks the link; one too long
            // is measured before it is copied, so it costs no memory here.
            match (
                event.data().dyn_into::<js_sys::ArrayBuffer>(),
                received.as_ref(),
            ) {
                (Ok(buffer), Some(sender)) if buffer.byte_length() as usize <= MAX_WIRE => {
                    let _ = sender.send(js_sys::Uint8Array::new(&buffer).to_vec());
                }
                _ => {
                    received.take();
                }
            }
        })
    };
    let on_open = {
        let opened = opened.clone();
        Closure::<dyn FnMut()>::new(move || {
            if let Some(opened) = opened.borrow_mut().take() {
                let _ = opened.send(true);
            }
        })
    };
    let on_end = {
        let (opened, received) = (opened.clone(), received.clone());
        Closure::<dyn FnMut()>::new(move || {
            if let Some(opened) = opened.borrow_mut().take() {
                let _ = opened.send(false);
            }
            received.borrow_mut().take();
        })
    };
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    socket.set_onclose(Some(on_end.as_ref().unchecked_ref()));
    socket.set_onerror(Some(on_end.as_ref().unchecked_ref()));
    // From here the socket closes however this ends, given up while opening
    // included.
    let socket = Socket {
        socket,
        _callbacks: (on_message, on_open, on_end),
    };

    if !open.await.unwrap_or(false) {
        return Err(io::Error::other(format!("{url} did not open")));
    }

    let (sending, mut to_send) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
    wasm_bindgen_futures::spawn_local(async move {
        while let Some(Some(bytes)) = to_send.recv().await {
            if socket.socket.send_with_u8_array(&bytes).is_err() {
                break;
            }
        }
        drop(socket);
    });
    Ok((BrowserRead(read), BrowserWrite(sending)))
}

type Callbacks = (
    Closure<dyn FnMut(MessageEvent)>,
    Closure<dyn FnMut()>,
    Closure<dyn FnMut()>,
);

/// A WebSocket with the callbacks it calls, which are let go of only once
/// the socket can call them no more.
struct Socket {
    socket: WebSocket,
    _callbacks: Callbacks,
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.socket.set_onmessage(None);
        self.socket.set_onopen(None);
        self.socket.set_onclose(None);
        self.socket.set_onerror(None);
        let _ = self.socket.close();
    }
}

impl WireRead for BrowserRead {
    async fn recv(&mut self) -> io::Result<Option<Vec<u8>>> {
        Ok(self.0.recv().await)
    }
}

impl WireWrite for BrowserWrite {
    async fn send(&mut self, message: &[u8]) -> io::Result<()> {
        self.0
            .send(Some(message.to_vec()))
            .map_err(|_| io::Error::other("the WebSocket closed"))
    }

    async fn close(&mut self) -> io::Result<()> {
        let _ = self.0.send(None);
        Ok(())
    }
}
