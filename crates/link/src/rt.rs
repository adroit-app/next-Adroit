//! The tasks and timers the link runs on: tokio's on native builds, the
//! browser's on wasm32, where no tokio runtime drives anything.

use std::future::Future;
use std::time::Duration;

use futures_util::future::{AbortHandle, Abortable, Either, select};

/// A task that ends when aborted.
pub struct Task(AbortHandle);

impl Task {
    pub fn abort(&self) {
        self.0.abort();
    }

    pub fn abort_handle(&self) -> AbortHandle {
        self.0.clone()
    }
}

/// Runs `future` beside the caller.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn(future: impl Future<Output = ()> + Send + 'static) -> Task {
    let (handle, registration) = AbortHandle::new_pair();
    tokio::spawn(async move {
        let _ = Abortable::new(future, registration).await;
    });
    Task(handle)
}

#[cfg(target_arch = "wasm32")]
pub fn spawn(future: impl Future<Output = ()> + 'static) -> Task {
    let (handle, registration) = AbortHandle::new_pair();
    wasm_bindgen_futures::spawn_local(async move {
        let _ = Abortable::new(future, registration).await;
    });
    Task(handle)
}

/// The runtime a task was started on, to start more on later from any
/// thread, as a value dropped on a thread of its own must.
#[derive(Clone)]
pub struct Runtime(#[cfg(not(target_arch = "wasm32"))] tokio::runtime::Handle);

impl Runtime {
    /// The runtime this is called on; on native builds, a tokio runtime must
    /// be running here.
    pub fn current() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self(tokio::runtime::Handle::current())
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) -> Task {
        let (handle, registration) = AbortHandle::new_pair();
        self.0.spawn(async move {
            let _ = Abortable::new(future, registration).await;
        });
        Task(handle)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn spawn(&self, future: impl Future<Output = ()> + 'static) -> Task {
        spawn(future)
    }
}

pub async fn sleep(duration: Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(duration).await;
    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::sleep(duration).await;
}

/// `future` ran out of time.
#[derive(Debug)]
pub struct Elapsed;

/// `future`, unless `duration` passes first.
pub async fn timeout<T>(duration: Duration, future: impl Future<Output = T>) -> Result<T, Elapsed> {
    let future = std::pin::pin!(future);
    let timer = std::pin::pin!(sleep(duration));
    match select(future, timer).await {
        Either::Left((value, _)) => Ok(value),
        Either::Right(_) => Err(Elapsed),
    }
}
