//! h2 owns user PING submission, ACK matching and graceful-shutdown PINGs.
//! Its public Ping is opaque, so preserve the eight bytes it actually wrote
//! for the Node callback rather than assuming a particular h2 payload.
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(crate) struct Capture(Arc<Mutex<Option<[u8; 8]>>>);

impl Capture {
    pub(super) fn sent(&self, bytes: [u8; 8]) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert(bytes);
    }

    fn take(&self) -> Option<[u8; 8]> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

pub(crate) struct Pings {
    handle: Option<h2::PingPong>,
    work: Option<BoxFuture<'static, (h2::PingPong, bool)>>,
    wire: Capture,
}

impl Pings {
    pub(crate) fn new(handle: Option<h2::PingPong>, wire: Capture) -> Self {
        Self {
            handle,
            work: None,
            wire,
        }
    }

    pub(crate) fn start(&mut self) -> bool {
        let Some(mut handle) = self.handle.take() else {
            return false;
        };
        self.wire.take();
        self.work = Some(Box::pin(async move {
            let ok = handle.ping(h2::Ping::opaque()).await.is_ok();
            (handle, ok)
        }));
        true
    }

    pub(crate) async fn complete(&mut self) -> Value {
        let Some(work) = &mut self.work else {
            return std::future::pending().await;
        };
        // The future lives on the session across canceled select! branches.
        let (handle, ok) = work.await;
        self.work = None;
        self.handle = Some(handle);
        let payload = self.wire.take().filter(|_| ok);
        json!({"pong":payload})
    }
}
