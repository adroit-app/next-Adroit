//! The browser's WebSocket as a link's transport. The socket stays in the
//! browser's own task; what it receives and what is to be sent cross to the
//! link through channels, so the transport is as any other.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::{mpsc, oneshot};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, MessageEvent, WebSocket};

use crate::{MAX_WIRE, WireRead, WireWrite};

/// Reads the browser WebSocket's binary messages.
pub struct BrowserRead(mpsc::UnboundedReceiver<Vec<u8>>);

/// Writes the browser WebSocket's binary messages.
pub struct BrowserWrite {
    sending: mpsc::Sender<Option<Vec<u8>>>,
    /// Set once the link closes the transport, rather than letting it go
    /// with what it sent unsent.
    finishing: Arc<AtomicBool>,
}

/// The most bytes the browser may hold unsent before a write waits, so the
/// link's own count of what waits for the peer is what waits.
const BUFFERED: u32 = 1 << 20;

/// How long a write that waits on the browser waits before it looks again.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_millis(10);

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

    let (sending, mut to_send) = mpsc::channel::<Option<Vec<u8>>>(1);
    let finishing = Arc::new(AtomicBool::new(false));
    let finished = finishing.clone();
    wasm_bindgen_futures::spawn_local(async move {
        // Until when a closing link's last messages may wait for the peer to
        // read, as long as a closed connection waits from its close. Kept
        // in time rather than in looks, as a tab in the background looks
        // far less often.
        let mut deadline: Option<f64> = None;
        'sending: while let Some(Some(bytes)) = to_send.recv().await {
            // The browser tells nothing when its buffer drains, so it is
            // looked at again a little later. A link let go without closing
            // ends the wait at once; one that is closing, once it has waited
            // as long as a closed connection does, whether or not its close
            // still waits to be taken.
            while socket.socket.buffered_amount() > BUFFERED {
                if socket.socket.ready_state() != WebSocket::OPEN {
                    break 'sending;
                }
                if finished.load(Ordering::Acquire) {
                    let now = js_sys::Date::now();
                    if now >= *deadline.get_or_insert(now + crate::CLOSING.as_millis() as f64) {
                        break 'sending;
                    }
                } else if to_send.is_closed() {
                    break 'sending;
                }
                crate::rt::sleep(LOOK_AGAIN).await;
            }
            if socket.socket.send_with_u8_array(&bytes).is_err() {
                break;
            }
        }
        drop(socket);
    });
    Ok((BrowserRead(read), BrowserWrite { sending, finishing }))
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
        self.sending
            .send(Some(message.to_vec()))
            .await
            .map_err(|_| io::Error::other("the WebSocket closed"))
    }

    /// Waits until what was sent before is with the browser, which sends it
    /// before it closes the socket.
    async fn close(&mut self) -> io::Result<()> {
        self.finishing.store(true, Ordering::Release);
        let _ = self.sending.send(None).await;
        Ok(())
    }
}
