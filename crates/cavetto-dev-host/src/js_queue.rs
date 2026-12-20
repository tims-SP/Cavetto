//! FIFO admission for one JS owner. The receiver sleeps on an empty
//! channel. No JS, timer, observer call or capacity wait runs under this lock.
use crate::JsCmd;
use cavetto_scene_mutation::contract::HostEvent;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

// Backpressure applies before accepting another control request. Keep
// lossless input admissible, including release after a burst of motion.
const REQUEST_LIMIT: usize = 256;

#[derive(Default)]
struct State {
    pending: VecDeque<(Instant, JsCmd)>,
    closed: bool,
    peak: usize,
    replaced: u64,
    rejected: u64,
    last_wait_us: u64,
    max_wait_us: u64,
}

enum Signal {
    #[cfg(feature = "node-compat")]
    NodeReady(cavetto_spidermonkey::Target),
    Command,
    Close,
}

#[derive(Clone)]
pub struct JsQueue {
    state: Arc<Mutex<State>>,
    ready: Arc<mpsc::Sender<Signal>>,
}

pub(super) struct Commands {
    state: Arc<Mutex<State>>,
    ready: mpsc::Receiver<Signal>,
}

pub(super) fn channel() -> (JsQueue, Commands) {
    let (wake, ready) = mpsc::channel();
    let state = Arc::new(Mutex::new(State::default()));
    (
        JsQueue {
            state: state.clone(),
            ready: Arc::new(wake),
        },
        Commands { state, ready },
    )
}

fn observation(event: &HostEvent) -> bool {
    match event.event_type.as_str() {
        "rangechange" => true,
        "drag" => {
            event.pointer_capture
                && event
                    .value
                    .as_ref()
                    .and_then(|v| v.get("phase"))
                    .and_then(Value::as_str)
                    == Some("move")
        }
        _ => false,
    }
}

// These two observations carry absolute values. Preserve every barrier,
// including a different listener route, Scene, generation or reply channel.
fn replaces(new: &JsCmd, previous: &JsCmd) -> bool {
    let (
        JsCmd::DispatchEvents {
            generation: g,
            events: a,
            reply: None,
        },
        JsCmd::DispatchEvents {
            generation: h,
            events: b,
            reply: None,
        },
    ) = (new, previous)
    else {
        return false;
    };
    g == h
        && !a.is_empty()
        && a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            observation(a)
                && observation(b)
                && a.event_type == b.event_type
                && a.phase == b.phase
                && a.window_id == b.window_id
                && a.scene_revision == b.scene_revision
                && a.target_node_id == b.target_node_id
                && a.public_id == b.public_id
        })
}

impl JsQueue {
    // One signal per readiness edge, independent of admission for control
    // requests. A generation must never keep its own owner thread alive.
    #[cfg(feature = "node-compat")]
    pub(super) fn node_waker(
        &self,
    ) -> impl Fn(cavetto_spidermonkey::Target) + Send + Sync + 'static {
        let sender = Arc::downgrade(&self.ready);
        move |target| {
            if let Some(tx) = sender.upgrade() {
                // A disconnected receiver means the owner already shut down.
                drop(tx.send(Signal::NodeReady(target)));
            }
        }
    }

    pub fn send(&self, command: JsCmd) -> Result<(), String> {
        let mut state = self.state.lock();
        if state.closed {
            state.rejected += 1;
            return Err("JS worker unavailable".into());
        }
        let now = Instant::now();
        if let Some(tail) = state.pending.back_mut() {
            if replaces(&command, &tail.1) {
                let retired = std::mem::replace(tail, (now, command));
                state.replaced += 1;
                drop(state);
                drop(retired);
                return Ok(());
            }
        }
        if state.pending.len() >= REQUEST_LIMIT && !matches!(command, JsCmd::DispatchEvents { .. })
        {
            state.rejected += 1;
            return Err("JS_QUEUE_OVERLOADED: command rejected before execution".into());
        }
        // Exactly one signal per FIFO slot, never one per replaced observation.
        self.ready
            .send(Signal::Command)
            .map_err(|_| "JS worker unavailable".to_string())?;
        state.pending.push_back((now, command));
        state.peak = state.peak.max(state.pending.len());
        Ok(())
    }

    // Stop admission and wake even an idle worker. The sentinel follows
    // all admitted commands, including a release after a drag.
    pub(super) fn close(&self) {
        let mut state = self.state.lock();
        if !state.closed {
            state.closed = true;
            let _ = self.ready.send(Signal::Close);
        }
    }

    pub fn telemetry(&self) -> Value {
        let state = self.state.lock();
        json!({
            "pending":state.pending.len(),
            "oldest_us":state.pending.front().map(|(t,_)| t.elapsed().as_micros() as u64),
            "peak":state.peak,
            "request_limit":REQUEST_LIMIT,
            "coalesced_observations":state.replaced,
            "rejected":state.rejected,
            "last_wait_us":state.last_wait_us,
            "max_wait_us":state.max_wait_us,
            "closed":state.closed,
        })
    }
}

impl Commands {
    pub fn recv(&self) -> Result<JsCmd, mpsc::RecvError> {
        match self.ready.recv()? {
            #[cfg(feature = "node-compat")]
            Signal::NodeReady(target) => Ok(JsCmd::NodeReady(target)),
            Signal::Command => Ok(self.take()),
            Signal::Close => Err(mpsc::RecvError),
        }
    }

    pub fn recv_timeout(&self, wait: Duration) -> Result<JsCmd, mpsc::RecvTimeoutError> {
        match self.ready.recv_timeout(wait)? {
            #[cfg(feature = "node-compat")]
            Signal::NodeReady(target) => Ok(JsCmd::NodeReady(target)),
            Signal::Command => Ok(self.take()),
            Signal::Close => Err(mpsc::RecvTimeoutError::Disconnected),
        }
    }

    fn take(&self) -> JsCmd {
        let mut state = self.state.lock();
        let (queued, command) = state
            .pending
            .pop_front()
            .expect("one command per ready signal");
        state.last_wait_us = queued.elapsed().as_micros() as u64;
        state.max_wait_us = state.max_wait_us.max(state.last_wait_us);
        command
    }
}

impl Drop for Commands {
    fn drop(&mut self) {
        let mut state = self.state.lock();
        state.closed = true;
        let pending = std::mem::take(&mut state.pending);
        drop(state);
        drop(pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::contract::EventPhase;

    fn drag(phase: &str, epoch: u64, generation: u64, target: u64) -> JsCmd {
        JsCmd::DispatchEvents {
            generation,
            events: vec![HostEvent {
                event_id: epoch,
                event_type: "drag".into(),
                target_node_id: target,
                public_id: None,
                window_id: "main".into(),
                scene_revision: 3,
                frame_id: None,
                phase: EventPhase::Target,
                point: None,
                key: None,
                modifiers: None,
                text: None,
                value: Some(json!({"phase":phase, "position":[epoch,0]})),
                checked: None,
                input_epoch: Some(epoch),
                scroll_delta: None,
                scroll_offset: None,
                pointer_capture: true,
                sequence: epoch,
                timestamp_monotonic_ns: 0,
            }],
            reply: None,
        }
    }

    #[test]
    fn close_preserves_admitted_inputs_and_rejects_surviving_senders() {
        let (queue, commands) = channel();
        let surviving = queue.clone();
        queue.send(drag("end", 1, 1, 1)).unwrap();
        queue.close();
        queue.close();
        assert!(surviving.send(drag("start", 2, 1, 1)).is_err());
        assert!(commands.recv().is_ok());
        assert!(matches!(
            commands.recv_timeout(Duration::ZERO),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn idle_owner_retains_latest_motion_and_all_ordering_barriers() {
        let (queue, rx) = channel();
        queue.send(drag("start", 1, 1, 1)).unwrap();
        for n in 2..=10_001 {
            queue.send(drag("move", n, 1, 1)).unwrap();
        }
        queue.send(drag("move", 10_002, 1, 2)).unwrap();
        queue.send(drag("move", 10_003, 2, 2)).unwrap();
        let mut acknowledged = drag("move", 10_004, 2, 2);
        if let JsCmd::DispatchEvents { reply, .. } = &mut acknowledged {
            *reply = Some(mpsc::channel().0);
        }
        queue.send(acknowledged).unwrap();
        queue.send(drag("move", 10_005, 2, 2)).unwrap();
        queue.send(drag("end", 10_006, 2, 2)).unwrap();
        queue.send(drag("cancel", 10_007, 1, 1)).unwrap();
        assert_eq!(queue.telemetry()["coalesced_observations"], 9_999);
        assert_eq!(queue.telemetry()["peak"], 8);
        for n in [1, 10_001, 10_002, 10_003, 10_004, 10_005, 10_006, 10_007] {
            let JsCmd::DispatchEvents { events, .. } = rx.recv().unwrap() else {
                panic!()
            };
            assert_eq!(events[0].input_epoch, Some(n));
        }
        assert_eq!(queue.telemetry()["pending"], 0);
        drop(queue);
        assert!(rx.recv().is_err());
    }

    #[test]
    fn rejects_before_accepting_control_work_and_keeps_release_order() {
        let (queue, rx) = channel();
        let read = || JsCmd::ReadProviders {
            provider_id: None,
            reply: mpsc::channel().0,
        };
        for _ in 0..REQUEST_LIMIT {
            queue.send(read()).unwrap();
        }
        assert!(queue
            .send(read())
            .unwrap_err()
            .contains("JS_QUEUE_OVERLOADED"));
        queue.send(drag("end", 9, 1, 1)).unwrap();
        assert_eq!(queue.telemetry()["rejected"], 1);
        for _ in 0..REQUEST_LIMIT {
            assert!(matches!(rx.recv().unwrap(), JsCmd::ReadProviders { .. }));
        }
        assert!(matches!(rx.recv().unwrap(), JsCmd::DispatchEvents { .. }));
        queue.send(read()).unwrap();
        drop(rx);
        assert!(queue.send(read()).unwrap_err().contains("unavailable"));
        assert_eq!(queue.telemetry()["pending"], 0);
    }
}
