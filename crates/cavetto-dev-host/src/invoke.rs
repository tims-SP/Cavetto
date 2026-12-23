//! One admission per framework.invoke chain. Never grant native input authority.
use super::{HostEvent, JsCmd, JsQueue, UiInputPermit};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub struct Request {
    pub(super) generation: u64,
    events: Vec<HostEvent>,
    permit: UiInputPermit,
    reply: mpsc::Sender<Result<(), String>>,
}

pub(super) fn submit(
    queue: &JsQueue,
    generation: u64,
    events: Vec<HostEvent>,
    timeout: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    let permit = UiInputPermit::until(deadline);
    let (reply, result) = mpsc::channel();
    queue.send(JsCmd::FrameworkInvoke(Request {
        generation,
        events,
        permit: permit.clone(),
        reply,
    }))?;
    result
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| {
            if permit.cancel() {
                UiInputPermit::EXPIRED
            } else {
                UiInputPermit::UNKNOWN
            }
        })?
}

impl Request {
    #[cfg(feature = "devtools")]
    pub(super) fn pending(&self) -> bool {
        self.permit.pending()
    }

    pub(super) fn reject(self, reason: &str) {
        let _ = self.reply.send(Err(reason.into()));
    }

    // Called on the owner after generation validation. Dispatch inline so
    // neither another turn nor another admission can split the listener chain.
    pub(super) fn dispatch(self, run: impl FnOnce(JsCmd)) {
        if !self.permit.try_begin() {
            self.reject(UiInputPermit::EXPIRED);
            return;
        }
        run(JsCmd::DispatchEvents {
            #[cfg(feature = "devtools")]
            recording: None,
            generation: self.generation,
            events: self.events,
            reply: Some(self.reply),
            native: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{framework_events, js_queue, Scene};
    use serde_json::json;

    fn click() -> Vec<HostEvent> {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["attr", 2, "id", "save"]),
                json!(["event", 2, "click", true]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let stamp = framework_events::Stamp {
            window: "main",
            frame: 1,
            sequence: 1,
            monotonic_ns: 1,
        };
        framework_events::resolve(&scene, "save", "click", None, stamp)
            .unwrap()
            .1
    }

    #[test]
    fn parked_invoke_expires_without_blocking_the_next_call() {
        let (queue, owner) = js_queue::channel();
        // Hold the owner until the caller has timed out, then drain in FIFO order.
        let expired = submit(&queue, 1, click(), Duration::from_millis(10));
        assert_eq!(expired.unwrap_err(), UiInputPermit::EXPIRED);
        let JsCmd::FrameworkInvoke(first) = owner.recv().unwrap() else {
            panic!("missing invoke")
        };
        first.dispatch(|_| panic!("late write"));
        let caller = queue.clone();
        let wait = Duration::from_secs(5);
        let next = std::thread::spawn(move || submit(&caller, 1, click(), wait));
        let JsCmd::FrameworkInvoke(request) = owner.recv_timeout(wait).unwrap() else {
            panic!("missing next invoke")
        };
        request.dispatch(|cmd| {
            let JsCmd::DispatchEvents {
                native: false,
                generation: 1,
                reply: Some(reply),
                ..
            } = cmd
            else {
                panic!("unexpected dispatch")
            };
            reply.send(Ok(())).unwrap();
        });
        next.join().unwrap().unwrap();
    }

    #[test]
    fn lost_invoke_reply_after_write_is_unknown_without_retry() {
        let (queue, owner) = js_queue::channel();
        let caller = queue.clone();
        let wait = Duration::from_secs(5);
        let result = std::thread::spawn(move || submit(&caller, 1, click(), wait));
        let JsCmd::FrameworkInvoke(request) = owner.recv_timeout(wait).unwrap() else {
            panic!("missing invoke")
        };
        let mut writes = Vec::new();
        request.dispatch(|cmd| {
            let JsCmd::DispatchEvents {
                events,
                reply: Some(reply),
                ..
            } = cmd
            else {
                panic!("unexpected dispatch")
            };
            writes.push(events[0].target_node_id);
            drop(reply);
        });
        assert_eq!(result.join().unwrap().unwrap_err(), UiInputPermit::UNKNOWN);
        assert_eq!(writes, [2]);
        assert_eq!(queue.telemetry()["pending"], 0);
    }
}
