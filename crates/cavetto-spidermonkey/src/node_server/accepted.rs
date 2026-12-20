// Spec: docs/specs/node-compat.md
//! A raw TLS listener exposes its accepted TCP endpoints before rustls
//! reads a ClientHello. The application can reject that particular socket.
use serde_json::{json, Value};
use tokio::sync::watch;

use super::{id, Event, Events};

pub(super) type Gate = watch::Sender<Option<bool>>;

pub(super) struct Guard {
    pub(super) token: u64,
    server: u64,
    events: Events,
    state: watch::Receiver<Option<bool>>,
}

impl Guard {
    pub(super) fn new(server: u64, mut info: Value, events: &Events) -> Result<Self, ()> {
        let token = id();
        info["rawToken"] = json!(token);
        let (tx, rx) = watch::channel(None);
        events
            .send(Event::RawConnection(server, token, info, tx))
            .map_err(|_| ())?;
        Ok(Self {
            token,
            server,
            events: events.clone(),
            state: rx,
        })
    }

    pub(super) async fn accepted(&mut self) -> bool {
        matches!(
            self.state.wait_for(Option::is_some).await.as_deref(),
            Ok(Some(true))
        )
    }
    async fn cancelled(&mut self) {
        let _ = self.state.wait_for(|v| *v == Some(false)).await;
    }
}

pub(super) async fn cancelled(connection: &mut Option<Guard>) {
    match connection {
        Some(guard) => guard.cancelled().await,
        None => std::future::pending().await,
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.events.send(Event::RawClosed(self.server, self.token));
    }
}
