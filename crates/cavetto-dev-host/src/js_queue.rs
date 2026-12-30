//! FIFO admission for one JS owner. The receiver sleeps on an empty
//! channel. No JS, timer, observer call or capacity wait runs under this lock.
mod delivery;
use crate::JsCmd;
use cavetto_scene_mutation::contract::HostEvent;
pub(crate) use delivery::cancel;
use delivery::native_input;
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
    // At most one weak registration per view. A queued command never
    // retains a window or calls its event loop while holding the queue lock.
    capacity_wakers: Vec<std::sync::Weak<dyn Fn() + Send + Sync>>,
    closed: bool,
    #[cfg(any(target_os = "android", test))]
    android_retired: bool,
    #[cfg(any(target_os = "android", test))]
    android_retired_pending: VecDeque<(Instant, JsCmd)>,
    peak: usize,
    replaced: u64,
    rejected: u64,
    native_pending: usize,
    cancelled: u64,
    last_wait_us: u64,
    max_wait_us: u64,
}

enum Signal {
    #[cfg(feature = "node-compat")]
    NodeReady(cavetto_spidermonkey::Target),
    StorageChanged,
    Command,
    Close,
}

#[derive(Clone)]
pub struct JsQueue {
    state: Arc<Mutex<State>>,
    ready: Arc<mpsc::Sender<Signal>>,
    // Set by the owner before publishing clones. The role cannot change on reload.
    pub(super) workspace_find: bool,
    pub(super) window_focus: bool,
    #[cfg(feature = "devtools")]
    pub(super) owner_recording: Arc<Mutex<Option<Arc<crate::OwnerRecording>>>>,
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
            workspace_find: false,
            window_focus: false,
            #[cfg(feature = "devtools")]
            owner_recording: Default::default(),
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
    if let (
        JsCmd::WindowFocus { generation: g, requested_at: now, .. },
        JsCmd::WindowFocus { generation: h, requested_at: before, .. },
    ) = (new, previous) {
        // No intervening work observes the intermediate state.
        return g == h && now >= before;
    }
    fn queued(command: &JsCmd) -> Option<(u64, &[HostEvent], Option<&cavetto_scene_mutation::Scene>)> {
        match command {
            JsCmd::DispatchEvents { generation, native: true, events, reply: None, .. } =>
                Some((*generation, events, None)),
            JsCmd::NativeEdit { generation, origin, events } =>
                Some((*generation, events, Some(origin))),
            _ => None,
        }
    }
    let (Some((g, a, origin)), Some((h, b, previous_origin))) = (queued(new), queued(previous)) else {
        return false;
    };
    let same_origin = match (origin, previous_origin) {
        (Some(first), Some(second)) => first.same_snapshot(second),
        (None, None) => true,
        _ => false,
    };
    g == h && same_origin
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
                && a.origin_node_id == b.origin_node_id
                && a.modifiers == b.modifiers
                && a.public_id == b.public_id
                && a.value.as_ref().and_then(|value| value.get("gesture"))
                    == b.value.as_ref().and_then(|value| value.get("gesture"))
        })
}

impl JsQueue {
    #[cfg(all(target_os = "ios", feature = "bundled-desktop", not(feature = "control-server")))]
    pub(super) fn owner_live(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let state = Arc::downgrade(&self.state);
        move || state.upgrade().is_some_and(|state| !state.lock().closed)
    }

    pub(super) fn storage_waker(&self) -> impl Fn() + Send + Sync + 'static {
        let sender = Arc::downgrade(&self.ready);
        move || {
            if let Some(tx) = sender.upgrade() {
                // This unbounded channel fails only after the owner has shut down.
                drop(tx.send(Signal::StorageChanged));
            }
        }
    }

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
        self.send_range(command, None)
    }

    pub(super) fn send_range(
        &self,
        command: JsCmd,
        on_capacity: Option<&std::sync::Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<(), String> {
        let mut state = self.state.lock();
        let native = native_input(&command);
        let rejection = if state.closed {
            Some("JS worker unavailable")
        } else if state.pending.len() >= REQUEST_LIMIT
            && !native
            // A notification paired with an existing attachment must be
            // able to clear the dashboard even after control admission stops.
            && !matches!(&command, JsCmd::ControlAttached(false))
        {
            if let Some(callback) = on_capacity {
                let waker = Arc::downgrade(callback);
                state.capacity_wakers.retain(|entry| entry.strong_count() != 0);
                if !state.capacity_wakers.iter().any(|entry| entry.ptr_eq(&waker)) {
                    state.capacity_wakers.push(waker);
                }
            }
            Some("JS_QUEUE_OVERLOADED: command not admitted to the JS owner")
        } else {
            None
        };
        if let Some(reason) = rejection {
            state.rejected += 1;
            drop(state);
            cancel(command, reason);
            return Err(reason.into());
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
        // Exactly one signal per FIFO slot, never one per replaced observation.
        if self.ready.send(Signal::Command).is_err() {
            state.rejected += 1;
            drop(state);
            let reason = "JS worker unavailable";
            cancel(command, reason);
            return Err(reason.into());
        }
        state.native_pending += usize::from(native);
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

    /// Stop this Android instance without waiting for the JS worker.
    /// The owner cancels unstarted commands when it next receives (or drops).
    /// A command already taken by that owner retains its completion authority.
    #[cfg(any(target_os = "android", test))]
    pub fn retire_android(&self) -> usize {
        let mut state = self.state.lock();
        if state.android_retired {
            return 0;
        }
        state.android_retired = true;
        state.closed = true;
        state.android_retired_pending = std::mem::take(&mut state.pending);
        let count = state.android_retired_pending.len();
        state.cancelled += count as u64;
        state.native_pending = 0;
        // Old command/readiness signals may precede Close. The Android receive
        // path checks retirement under the same lock as command ownership.
        let _ = self.ready.send(Signal::Close);
        count
    }

    pub fn telemetry(&self) -> Value {
        let state = self.state.lock();
        json!({
            "pending":state.pending.len(),
            "oldest_us":state.pending.front().map(|(t,_)| t.elapsed().as_micros() as u64),
            "peak":state.peak,
            "native_pending":state.native_pending,
            "cancelled":state.cancelled,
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
    /// Shutdown stops new OS prompts and uncommitted deliveries immediately.
    /// Already accepted input still drains before the ordered close sentinel.
    pub(super) fn is_closed(&self) -> bool {
        self.state.lock().closed
    }

    pub fn recv(&self) -> Result<JsCmd, mpsc::RecvError> {
        self.receive(self.ready.recv()?)
    }

    pub fn recv_timeout(&self, wait: Duration) -> Result<JsCmd, mpsc::RecvTimeoutError> {
        self.receive(self.ready.recv_timeout(wait)?)
            .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
    }

    fn receive(&self, signal: Signal) -> Result<JsCmd, mpsc::RecvError> {
        #[cfg(any(target_os = "android", test))]
        let mut state = self.state.lock();
        #[cfg(any(target_os = "android", test))]
        if state.android_retired {
            let pending = std::mem::take(&mut state.android_retired_pending);
            drop(state);
            for (_, command) in pending {
                cancel(
                    command,
                    "JS_QUEUE_CANCELLED: Android session retired before execution",
                );
            }
            return Err(mpsc::RecvError);
        }
        match signal {
            #[cfg(feature = "node-compat")]
            Signal::NodeReady(target) => Ok(JsCmd::NodeReady(target)),
            Signal::StorageChanged => Ok(JsCmd::StorageChanged),
            Signal::Close => Err(mpsc::RecvError),
            Signal::Command => {
                #[cfg(not(any(target_os = "android", test)))]
                let mut state = self.state.lock();
                let (queued, command) = state
                    .pending
                    .pop_front()
                    .expect("one command per ready signal");
                state.native_pending -= usize::from(native_input(&command));
                state.last_wait_us = queued.elapsed().as_micros() as u64;
                state.max_wait_us = state.max_wait_us.max(state.last_wait_us);
                if !state.closed && state.pending.len() < REQUEST_LIMIT
                    && !state.capacity_wakers.is_empty()
                {
                    let wakers = std::mem::take(&mut state.capacity_wakers);
                    drop(state);
                    for waker in wakers {
                        if let Some(callback) = waker.upgrade() {
                            callback();
                        }
                    }
                }
                Ok(command)
            }
        }
    }
}

impl Drop for Commands {
    fn drop(&mut self) {
        let mut state = self.state.lock();
        state.closed = true;
        let pending = std::mem::take(&mut state.pending);
        state.cancelled += pending.len() as u64;
        state.native_pending = 0;
        #[cfg(any(target_os = "android", test))]
        let retired = std::mem::take(&mut state.android_retired_pending);
        drop(state);
        for (_, command) in pending {
            cancel(command, "JS_QUEUE_CANCELLED: owner closed before execution");
        }
        #[cfg(any(target_os = "android", test))]
        for (_, command) in retired {
            cancel(
                command,
                "JS_QUEUE_CANCELLED: Android session retired before execution",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::contract::EventPhase;
    use cavetto_scene_mutation::ui_backend::UiEventSink;

    #[test]
    fn window_focus_is_opt_in_and_preserves_fifo_barriers() {
        let (mut queue, receiver) = channel();
        assert!(queue.window_focus_handler(1).is_none());
        queue.window_focus = true;
        let focus = queue.window_focus_handler(1).unwrap();
        let old = Instant::now();
        let now = old + Duration::from_millis(1);
        focus(false, old);
        focus(true, now);
        queue.send(JsCmd::ControlAttached(false)).unwrap();
        focus(false, now);
        focus(true, old);
        queue.window_focus_handler(2).unwrap()(false, now);
        assert_eq!(queue.telemetry()["pending"], 5);
        let observed = || match receiver.recv().unwrap() {
            JsCmd::WindowFocus { generation, focused, requested_at } =>
                (generation, focused, requested_at),
            _ => panic!("focus must arrive as a host observation"),
        };
        assert_eq!(observed(), (1, true, now));
        assert!(matches!(receiver.recv(), Ok(JsCmd::ControlAttached(false))));
        assert_eq!(observed(), (1, false, now));
        assert_eq!(observed(), (1, true, old));
        assert_eq!(observed(), (2, false, now));
        queue.close();
        focus(false, now);
        assert_eq!(queue.telemetry()["pending"], 0);
    }

    #[test]
    fn storage_changes_wake_an_idle_owner_without_pinning_its_queue() {
        let (queue, receiver) = channel();
        let wake = queue.storage_waker();
        wake();
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(1)),
            Ok(JsCmd::StorageChanged)
        ));
        assert_eq!(queue.telemetry()["pending"], 0);
        drop(queue);
        wake();
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn a_retired_storage_waker_cannot_signal_a_replacement_queue() {
        let (old, old_receiver) = channel();
        let retired = old.storage_waker();
        drop(old);
        let (next, receiver) = channel();
        retired();
        assert!(matches!(
            old_receiver.recv_timeout(Duration::ZERO),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        assert!(matches!(
            receiver.recv_timeout(Duration::ZERO),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        next.storage_waker()();
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(1)),
            Ok(JsCmd::StorageChanged)
        ));
        assert_eq!(next.telemetry()["pending"], 0);
    }

    #[test]
    fn find_is_opt_in_never_an_activation_and_declines_a_closed_queue() {
        let (mut queue, receiver) = channel();
        let scene = cavetto_scene_mutation::Scene::default();
        assert!(!queue.request_find(3, &scene));
        assert_eq!(queue.telemetry()["pending"], 0);
        queue.workspace_find = true;
        assert!(queue.request_find(3, &scene));
        let JsCmd::WindowFind { generation, origin } = receiver.recv().unwrap() else {
            panic!("expected a window command, never a click")
        };
        assert_eq!(generation, 3);
        assert!(origin.same_snapshot(&scene));
        queue.close();
        assert!(!queue.request_find(3, &scene));
    }

    #[test]
    fn replay_motion_retains_every_sample_and_cannot_bypass_admission() {
        let (queue, receiver) = channel();
        let replay = |n| {
            let JsCmd::DispatchEvents { events, .. } = drag("move", n, 1, 1) else {
                unreachable!()
            };
            queue.dispatch_events(1, events, None)
        };
        for n in 1..=REQUEST_LIMIT as u64 {
            replay(n).unwrap();
        }
        assert!(replay(REQUEST_LIMIT as u64 + 1)
            .unwrap_err()
            .starts_with("JS_QUEUE_OVERLOADED"));
        assert_eq!(queue.telemetry()["coalesced_observations"], 0);
        for n in 1..=REQUEST_LIMIT as u64 {
            let JsCmd::DispatchEvents {
                events,
                native: false,
                ..
            } = receiver.recv().unwrap()
            else {
                panic!()
            };
            assert_eq!(events[0].sequence, n);
        }
    }

    #[test]
    fn delegated_motion_is_coalesced_only_for_the_same_bubbling_origin() {
        let (queue, receiver) = channel();
        for (seq, origin) in [(1, 9), (2, 10), (3, 10), (4, 9)] {
            let mut command = drag("move", seq, 1, 7);
            if let JsCmd::DispatchEvents { events, .. } = &mut command {
                events[0].origin_node_id = Some(origin);
                events[0].phase = EventPhase::Bubble;
            }
            queue.send(command).unwrap();
        }
        assert_eq!(queue.telemetry()["coalesced_observations"], 1);
        for (seq, origin) in [(1, 9), (3, 10), (4, 9)] {
            let JsCmd::DispatchEvents { events, .. } = receiver.recv().unwrap() else {
                panic!()
            };
            assert_eq!(events[0].sequence, seq);
            assert_eq!(events[0].origin_node_id, Some(origin));
        }
    }

    #[test]
    fn a_busy_queue_admits_focus_restoration_after_native_work() {
        let (mut queue, receiver) = channel();
        queue.window_focus = true;
        for _ in 0..REQUEST_LIMIT {
            queue.send(JsCmd::StorageUsage { reply: mpsc::channel().0 }).unwrap();
        }
        let report = queue.window_focus_handler(1).unwrap();
        report(false, Instant::now());
        queue.send(drag("end", 1, 1, 1)).unwrap();
        report(true, Instant::now());
        assert_eq!(queue.telemetry()["native_pending"], 3);
        for _ in 0..REQUEST_LIMIT {
            assert!(matches!(receiver.recv(), Ok(JsCmd::StorageUsage { .. })));
        }
        assert!(matches!(receiver.recv(), Ok(JsCmd::WindowFocus { focused: false, .. })));
        assert!(matches!(receiver.recv(), Ok(JsCmd::DispatchEvents { .. })));
        assert!(matches!(receiver.recv(), Ok(JsCmd::WindowFocus { focused: true, .. })));
        assert_eq!(queue.telemetry()["native_pending"], 0);
    }

    #[test]
    fn overload_rejects_rpc_and_replay_but_keeps_native_edits_and_release() {
        let (queue, receiver) = channel();
        for _ in 0..REQUEST_LIMIT {
            queue
                .send(JsCmd::StorageUsage {
                    reply: mpsc::channel().0,
                })
                .unwrap();
        }
        let (reply, result) = mpsc::channel();
        for ack in [Some(reply), None] {
            let rejected = queue
                .send(JsCmd::DispatchEvents {
                    #[cfg(feature = "devtools")]
                    recording: None,
                    native: false,
                    events: vec![],
                    generation: 1,
                    reply: ack,
                })
                .unwrap_err();
            assert!(rejected.starts_with("JS_QUEUE_OVERLOADED"));
        }
        assert!(result
            .try_recv()
            .unwrap()
            .unwrap_err()
            .starts_with("JS_QUEUE_OVERLOADED"));
        for text in ["你", "你好"] {
            let JsCmd::DispatchEvents { mut events, .. } = drag("move", 1, 1, 1) else {
                panic!()
            };
            events[0].event_type = "input".into();
            events[0].text = Some(text.into());
            queue
                .send(JsCmd::NativeEdit {
                    generation: 1,
                    origin: Default::default(),
                    events,
                })
                .unwrap();
        }
        queue.send(drag("end", 2, 1, 1)).unwrap();
        queue.send(JsCmd::ControlAttached(false)).unwrap();
        assert_eq!(queue.telemetry()["native_pending"], 3);
        for _ in 0..REQUEST_LIMIT {
            assert!(matches!(
                receiver.recv().unwrap(),
                JsCmd::StorageUsage { .. }
            ));
        }
        for text in ["你", "你好"] {
            let JsCmd::NativeEdit { events, .. } = receiver.recv().unwrap() else {
                panic!()
            };
            assert_eq!(events[0].text.as_deref(), Some(text));
        }
        assert!(matches!(
            receiver.recv().unwrap(),
            JsCmd::DispatchEvents { .. }
        ));
        assert!(matches!(
            receiver.recv().unwrap(),
            JsCmd::ControlAttached(false)
        ));
        assert_eq!(queue.telemetry()["native_pending"], 0);
    }

    #[test]
    fn a_retiring_owner_cancels_unstarted_replies_outside_the_queue_lock() {
        let (queue, receiver) = channel();
        let (reply, result) = mpsc::channel();
        queue.send(JsCmd::StorageUsage { reply }).unwrap();
        queue.send(drag("start", 5, 1, 1)).unwrap();
        drop(receiver);
        assert!(result
            .try_recv()
            .unwrap()
            .unwrap_err()
            .starts_with("JS_QUEUE_CANCELLED"));
        assert_eq!(queue.telemetry()["cancelled"], 2);
        assert_eq!(queue.telemetry()["native_pending"], 0);
    }

    #[test]
    fn android_retirement_cancels_each_unstarted_reply_once_on_the_owner() {
        let (queue, owner) = channel();
        let (reply_a, result_a) = mpsc::channel();
        let (reply_b, result_b) = mpsc::channel();
        queue.send(JsCmd::StorageUsage { reply: reply_a }).unwrap();
        queue.send(JsCmd::StorageUsage { reply: reply_b }).unwrap();
        queue.send(drag("end", 1, 9, 1)).unwrap();
        assert_eq!(queue.retire_android(), 3);
        assert_eq!(queue.retire_android(), 0);
        // Retirement does not run cancellation/destructors on the UI caller.
        assert!(matches!(
            result_a.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        // The first stale Command signal must not pop the now-drained FIFO.
        assert!(owner.recv().is_err());
        for result in [result_a, result_b] {
            assert_eq!(
                result.try_recv().unwrap(),
                Err("JS_QUEUE_CANCELLED: Android session retired before execution".into())
            );
            assert!(matches!(
                result.try_recv(),
                Err(mpsc::TryRecvError::Disconnected)
            ));
        }
        assert!(matches!(
            owner.recv_timeout(Duration::ZERO),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        assert_eq!(queue.telemetry()["cancelled"], 3);
        assert_eq!(queue.telemetry()["pending"], 0);
        assert_eq!(queue.telemetry()["native_pending"], 0);
        drop(owner);
        assert_eq!(queue.telemetry()["cancelled"], 3);
    }

    #[test]
    fn android_retirement_does_not_cancel_an_owned_command_or_another_instance() {
        let (old, owner) = channel();
        let stale_sender = old.clone();
        let (active_reply, active_result) = mpsc::channel();
        let (pending_reply, pending_result) = mpsc::channel();
        old.send(JsCmd::StorageUsage {
            reply: active_reply,
        })
        .unwrap();
        old.send(JsCmd::StorageUsage {
            reply: pending_reply,
        })
        .unwrap();
        let active = owner.recv().unwrap();
        assert_eq!(old.retire_android(), 1);
        assert!(owner.recv().is_err());
        assert!(pending_result.try_recv().unwrap().is_err());
        assert!(matches!(
            active_result.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        let JsCmd::StorageUsage { reply } = active else {
            panic!("owner retained the command");
        };
        reply.send(Ok(json!({"completed": true}))).unwrap();
        assert_eq!(active_result.recv().unwrap().unwrap()["completed"], true);
        let (rejected_reply, rejected_result) = mpsc::channel();
        assert!(stale_sender
            .send(JsCmd::StorageUsage {
                reply: rejected_reply
            })
            .is_err());
        assert!(rejected_result.try_recv().unwrap().is_err());
        assert!(matches!(
            rejected_result.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        let (new, new_owner) = channel();
        new.send(drag("start", 2, 10, 1)).unwrap();
        assert!(matches!(
            new_owner.recv().unwrap(),
            JsCmd::DispatchEvents { generation: 10, .. }
        ));
        assert!(!new_owner.is_closed());
    }

    #[test]
    fn android_retirement_rejects_late_wakes_and_owner_drop_cancels_the_batch() {
        let (queue, owner) = channel();
        let storage_wake = queue.storage_waker();
        storage_wake();
        let (reply, result) = mpsc::channel();
        queue.send(JsCmd::StorageUsage { reply }).unwrap();
        assert_eq!(queue.retire_android(), 1);
        storage_wake();
        // A readiness signal ordered before retirement is also invalid now.
        assert!(owner.recv().is_err());
        assert!(result.try_recv().unwrap().is_err());
        assert!(matches!(
            owner.recv_timeout(Duration::ZERO),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        let (queue, owner) = channel();
        let (reply, result) = mpsc::channel();
        queue.send(JsCmd::StorageUsage { reply }).unwrap();
        queue.retire_android();
        drop(owner);
        assert!(result.try_recv().unwrap().is_err());
        assert!(matches!(
            result.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        assert_eq!(queue.telemetry()["cancelled"], 1);
    }

    #[test]
    fn android_unretired_signals_and_normal_close_preserve_valid_commands() {
        let (queue, owner) = channel();
        let wake = queue.storage_waker();
        wake();
        let (reply, result) = mpsc::channel();
        queue.send(JsCmd::StorageUsage { reply }).unwrap();
        queue.send(drag("end", 1, 9, 1)).unwrap();
        queue.close();
        assert!(matches!(owner.recv().unwrap(), JsCmd::StorageChanged));
        let JsCmd::StorageUsage { reply } = owner.recv().unwrap() else {
            panic!("a non-retired readiness signal must not discard a valid command");
        };
        reply.send(Ok(json!({"valid": true}))).unwrap();
        assert_eq!(result.recv().unwrap().unwrap()["valid"], true);
        assert!(matches!(
            owner.recv().unwrap(),
            JsCmd::DispatchEvents { generation: 9, .. }
        ));
        assert!(owner.recv().is_err());
        assert_eq!(queue.telemetry()["cancelled"], 0);
        assert_eq!(queue.telemetry()["pending"], 0);
    }

    fn drag(phase: &str, epoch: u64, generation: u64, target: u64) -> JsCmd {
        JsCmd::DispatchEvents {
            #[cfg(feature = "devtools")]
            recording: None,
            native: true,
            generation,
            events: vec![HostEvent {
                event_id: epoch,
                event_type: "drag".into(),
                target_node_id: target,
                origin_node_id: None,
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
    fn captured_drag_moves_replace_only_within_one_gesture_and_snapshot() {
        let scene = cavetto_scene_mutation::Scene::default();
        let native = |phase, gesture, origin: &cavetto_scene_mutation::Scene| {
            let JsCmd::DispatchEvents { mut events, .. } = drag(phase, 1, 1, 1) else {
                unreachable!();
            };
            events[0].value.as_mut().unwrap()["gesture"] = json!(gesture);
            JsCmd::NativeEdit { generation: 1, origin: origin.clone(), events }
        };
        let move_one = native("move", "1", &scene);
        assert!(replaces(&native("move", "1", &scene), &move_one));
        assert!(!replaces(&native("move", "2", &scene), &move_one));
        assert!(!replaces(&native("end", "1", &scene), &move_one));
        assert!(!replaces(&native("cancel", "1", &scene), &move_one));
        let new_scene = cavetto_scene_mutation::Scene::default();
        assert!(!replaces(&native("move", "1", &new_scene), &move_one));
    }

    #[test]
    fn close_preserves_admitted_inputs_and_rejects_surviving_senders() {
        let (queue, commands) = channel();
        let surviving = queue.clone();
        queue.send(drag("end", 1, 1, 1)).unwrap();
        assert!(!commands.is_closed());
        queue.close();
        queue.close();
        assert!(commands.is_closed());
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
    fn native_input_cannot_replace_an_equivalent_control_observation() {
        let a = drag("move", 1, 1, 1);
        let mut b = drag("move", 2, 1, 1);
        assert!(replaces(&b, &a));
        if let JsCmd::DispatchEvents { native, .. } = &mut b {
            *native = false;
        }
        assert!(!replaces(&a, &b));
        assert!(!replaces(&b, &a));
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
