use serde_json::Value;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub(crate) enum DebugCmd {
    SyncBreakpoints(Vec<(String, u32)>),
    Eval {
        frame_index: u32,
        expression: String,
    },
    Step {
        action: String,
    },
    Snapshot,
    SetVariable {
        frame_index: u32,
        name: String,
        value: Value,
    },
}

impl DebugCmd {
    pub(crate) fn to_json(&self) -> Option<String> {
        match self {
            DebugCmd::SyncBreakpoints(bps) => Some(
                serde_json::json!({
                    "op": "sync_breakpoints",
                    "breakpoints": bps,
                })
                .to_string(),
            ),
            DebugCmd::Eval {
                frame_index,
                expression,
            } => Some(
                serde_json::json!({
                    "op": "eval",
                    "frameIndex": frame_index,
                    "expression": expression,
                })
                .to_string(),
            ),
            DebugCmd::Step { action } => Some(
                serde_json::json!({
                    "op": "step",
                    "action": action,
                })
                .to_string(),
            ),
            DebugCmd::Snapshot => Some(serde_json::json!({"op": "snapshot"}).to_string()),
            DebugCmd::SetVariable {
                frame_index,
                name,
                value,
            } => Some(
                serde_json::json!({
                    "op": "set_variable",
                    "frameIndex": frame_index,
                    "name": name,
                    "value": value,
                })
                .to_string(),
            ),
        }
    }
}

mod watchdog;
use watchdog::WaitClock;

/// The runtime's pause lease is also bounded here so a disconnected
/// controller cannot leave a target parked until the next RPC.
const PAUSE_LIMIT: Duration = Duration::from_secs(120);

struct DebugInner {
    clock: WaitClock,
    batch: Option<mpsc::SyncSender<()>>,
    deadline: Option<Instant>,
    controller_deadline: Option<Instant>,
    detached: bool,
    reset_hooks: bool,
    expired: bool,
    paused: bool,
    pause_seq: u64,
    turn_seq: u64,
    pause_requested: bool,
    breakpoints: Vec<(String, u32)>,
    active_pause: Option<(String, Vec<Value>)>,
    unconsumed_pause: Option<(String, Vec<Value>)>,
    cmd_queue: std::collections::VecDeque<DebugCmd>,
    eval_waiter: Option<mpsc::SyncSender<Result<Value, String>>>,
    step_waiter: Option<(u64, u64, mpsc::SyncSender<Result<(), String>>)>,
    closed: bool,
}

impl Default for DebugInner {
    fn default() -> Self {
        Self {
            clock: WaitClock::default(),
            batch: None,
            deadline: None,
            controller_deadline: None,
            detached: false,
            reset_hooks: false,
            expired: false,
            paused: false,
            pause_seq: 0,
            turn_seq: 0,
            pause_requested: false,
            breakpoints: Vec::new(),
            active_pause: None,
            unconsumed_pause: None,
            cmd_queue: std::collections::VecDeque::new(),
            eval_waiter: None,
            step_waiter: None,
            closed: false,
        }
    }
}

pub(crate) struct DebugSession {
    state: Mutex<DebugInner>,
    cv: Condvar,
    pub(crate) pause_flag: AtomicBool,
    interrupt_cb: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl Default for DebugSession {
    fn default() -> Self {
        Self {
            state: Mutex::new(DebugInner::default()),
            cv: Condvar::new(),
            pause_flag: AtomicBool::new(false),
            interrupt_cb: Mutex::new(None),
        }
    }
}

impl DebugSession {
    pub(crate) fn set_interrupt_hook(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.interrupt_cb.lock().unwrap() = Some(Box::new(hook));
    }

    pub(crate) fn clear_interrupt_hook(&self) {
        *self.interrupt_cb.lock().unwrap() = None;
    }

    pub(crate) fn begin_turn(&self, batch: Option<mpsc::SyncSender<()>>) {
        let mut g = self.state.lock().unwrap();
        g.clock = WaitClock::default();
        g.batch = batch;
    }

    // Only an actual control wait is exempt. Evaluating a paused frame
    // still consumes this VM's budget and must keep its own deadline.
    pub(crate) fn pending_limit(&self, start: Instant, now: Instant, limit: Duration) -> Duration {
        let g = self.state.lock().unwrap();
        let left = limit.saturating_sub(g.clock.elapsed(start, now));
        if g.clock.waiting() && !left.is_zero() {
            // The VM wakes the batch on resume, including lease expiry.
            // Bound even the all-parked host wait by one pause lease.
            PAUSE_LIMIT
        } else {
            left
        }
    }

    /// A breakpoint just before a deadline should park both owners rather
    /// than repeatedly polling a nearly exhausted budget.
    pub(crate) fn wait_budget(&self, start: Instant, limit: Duration) -> Duration {
        let mut g = self.state.lock().unwrap();
        loop {
            let remaining = limit.saturating_sub(g.clock.elapsed(start, Instant::now()));
            if remaining.is_zero() || !g.clock.waiting() {
                return remaining;
            }
            g = self.cv.wait(g).unwrap();
        }
    }

    pub(crate) fn execution_time(&self, start: Instant, end: Instant) -> Duration {
        self.state.lock().unwrap().clock.elapsed(start, end)
    }

    pub(crate) fn snapshot_sync_inputs(&self) -> (Vec<(String, u32)>, bool, bool) {
        let mut g = self.state.lock().unwrap();
        let pause_now = g.pause_requested;
        g.pause_requested = false;
        self.pause_flag.store(false, Ordering::Release);
        (
            g.breakpoints.clone(),
            pause_now,
            std::mem::take(&mut g.reset_hooks),
        )
    }

    pub(crate) fn finish_turn(&self) {
        let waiter = {
            let mut g = self.state.lock().unwrap();
            g.batch = None;
            g.turn_seq = g.turn_seq.saturating_add(1);
            if !g.paused {
                g.step_waiter.take().map(|(_, _, tx)| tx)
            } else {
                None
            }
        };
        if let Some(tx) = waiter {
            let _ = tx.send(Ok(()));
        }
    }

    /// Called synchronously on the SpiderMonkey worker thread while paused inside `inspector.js`.
    pub(crate) fn exchange_pause(&self, reason: String, frames: Vec<Value>) -> Option<DebugCmd> {
        let mut g = self.state.lock().unwrap();
        if g.closed || g.detached || g.reset_hooks {
            return None;
        }
        if !g.paused {
            g.deadline = Some(Instant::now() + PAUSE_LIMIT);
            g.pause_requested = false;
            self.pause_flag.store(false, Ordering::Release);
            g.paused = true;
            g.pause_seq = g.pause_seq.saturating_add(1);
            g.active_pause = Some((reason.clone(), frames.clone()));
            g.unconsumed_pause = Some((reason, frames));
            let seq = g.pause_seq;
            if let Some((orig_pause_seq, _, _)) = g.step_waiter {
                if seq > orig_pause_seq {
                    if let Some((_, _, tx)) = g.step_waiter.take() {
                        let _ = tx.send(Ok(()));
                    }
                }
            }
            self.cv.notify_all();
        }
        loop {
            if !g.paused || g.closed {
                return None;
            }
            let now = Instant::now();
            let deadline = g.deadline.expect("paused target has a deadline");
            let remaining = g
                .controller_deadline
                .map_or(deadline, |end| end.min(deadline))
                .saturating_duration_since(now);
            if remaining.is_zero() {
                g.expired = true;
                self.release(&mut g);
                return None;
            }
            if let Some(cmd) = g.cmd_queue.pop_front() {
                if matches!(cmd, DebugCmd::Step { .. }) {
                    g.paused = false;
                    g.deadline = None;
                    g.active_pause = None;
                    g.unconsumed_pause = None;
                    if let Some(tx) = g.eval_waiter.take() {
                        let _ = tx.send(Err("resumed before debugger request completed".into()));
                    }
                    if matches!(cmd, DebugCmd::Step { ref action } if action == "continue") {
                        if let Some((_, _, tx)) = g.step_waiter.take() {
                            let _ = tx.send(Ok(()));
                        }
                    }
                    self.cv.notify_all();
                }
                return Some(cmd);
            }
            // Only the time actually waiting for a controller is free.
            // Running an inspector expression can execute target JS too.
            g.clock.park(Instant::now());
            if let Some(batch) = &g.batch {
                let _ = batch.try_send(());
            }
            (g, _) = self.cv.wait_timeout(g, remaining).unwrap();
            g.clock.resume(Instant::now());
            if let Some(batch) = &g.batch {
                let _ = batch.try_send(());
            }
            self.cv.notify_all();
        }
    }

    pub(crate) fn complete_eval(&self, result: Result<Value, String>) {
        let waiter = {
            let mut g = self.state.lock().unwrap();
            g.eval_waiter.take()
        };
        if let Some(tx) = waiter {
            let _ = tx.send(result);
        }
    }

    pub(crate) fn is_paused_flag(&self) -> bool {
        self.state.lock().unwrap().paused
    }

    fn release(&self, g: &mut DebugInner) {
        g.paused = false;
        g.detached = true;
        g.controller_deadline = None;
        g.reset_hooks = true;
        g.pause_requested = false;
        g.deadline = None;
        g.active_pause = None;
        g.unconsumed_pause = None;
        g.breakpoints.clear();
        g.cmd_queue.clear();
        self.pause_flag.store(false, Ordering::Release);
        if let Some(tx) = g.eval_waiter.take() {
            let _ = tx.try_send(Err("debugger detached".into()));
        }
        if let Some((_, _, tx)) = g.step_waiter.take() {
            let _ = tx.try_send(Err("debugger detached".into()));
        }
        self.cv.notify_all();
    }

    // The owner has exceeded its hard turn budget. Invalidate an active
    // stop before waking its caller, even if the inspector is mid-evaluation.
    pub(crate) fn expire_turn(&self) {
        let mut g = self.state.lock().unwrap();
        g.closed = true;
        g.expired |= g.paused;
        self.release(&mut g);
    }

    pub(crate) fn detach(&self) {
        let mut g = self.state.lock().unwrap();
        g.closed = true;
        self.release(&mut g);
    }
}

/// Host-side live debugger controller attached to one SpiderMonkey generation.
#[derive(Clone)]
pub struct DebugControl {
    session: Arc<DebugSession>,
}

impl DebugControl {
    pub(crate) fn new(session: Arc<DebugSession>) -> Self {
        Self { session }
    }

    /// Restrict this target to the remaining lifetime of its controller.
    /// A renewed lease can extend that lifetime but never a single pause.
    pub fn set_lease(&self, remaining: Duration) {
        let mut g = self.session.state.lock().unwrap();
        let now = Instant::now();
        g.controller_deadline = Some(now.checked_add(remaining).unwrap_or(now));
        self.session.cv.notify_all();
    }

    /// End the current controller's pause and hooks without terminating the VM.
    /// A later explicit breakpoint or pause can arm this target again.
    pub fn disconnect(&self) {
        let mut g = self.session.state.lock().unwrap();
        self.session.release(&mut g);
    }

    /// Permanently disarm this generation before joining its owner.
    pub fn shutdown(&self) {
        self.session.detach();
    }

    /// Consume notification of a stop ended by a lease or execution deadline.
    pub fn take_expired_pause(&self) -> bool {
        std::mem::take(&mut self.session.state.lock().unwrap().expired)
    }

    /// Whether a host dispatch can hit an installed source breakpoint.
    pub fn has_breakpoints(&self) -> bool {
        !self.session.state.lock().unwrap().breakpoints.is_empty()
    }

    /// True until the worker consumes an explicit pause request.
    pub fn pause_requested(&self) -> bool {
        self.session.pause_flag.load(Ordering::Acquire)
    }

    pub fn is_paused(&self) -> bool {
        self.session.is_paused_flag()
    }

    pub fn take_pending_pause(&self) -> Option<(String, Vec<Value>)> {
        self.session.state.lock().unwrap().unconsumed_pause.take()
    }

    pub fn active_frames(&self) -> Option<Vec<Value>> {
        self.session
            .state
            .lock()
            .unwrap()
            .active_pause
            .as_ref()
            .map(|(_, frames)| frames.clone())
    }

    pub fn set_breakpoint(&self, file: &str, line: u32) -> Result<(), String> {
        if file.trim().is_empty() || line == 0 {
            return Err("invalid breakpoint location".into());
        }
        let mut g = self.session.state.lock().unwrap();
        if g.closed {
            return Err("target debugger is closed".into());
        }
        g.detached = false;
        let entry = (file.to_string(), line);
        if !g.breakpoints.contains(&entry) {
            g.breakpoints.push(entry);
        }
        if g.paused {
            let bps = g.breakpoints.clone();
            g.cmd_queue.push_back(DebugCmd::SyncBreakpoints(bps));
            self.session.cv.notify_all();
        }
        Ok(())
    }

    pub fn arm_pause(&self) -> Result<bool, String> {
        let already_paused = {
            let mut g = self.session.state.lock().unwrap();
            if g.closed {
                return Err("target debugger is closed".into());
            }
            if g.paused {
                true
            } else {
                g.detached = false;
                g.pause_requested = true;
                self.session.pause_flag.store(true, Ordering::Release);
                false
            }
        };
        if !already_paused {
            if let Some(ref hook) = *self.session.interrupt_cb.lock().unwrap() {
                hook();
            }
        }
        Ok(already_paused)
    }

    pub fn wait_until_paused(&self, timeout: Duration) -> Option<Vec<Value>> {
        self.wait_for_pause(timeout, false)
    }

    /// Consume a pause in the synchronous control reply. The asynchronous
    /// poll must not publish another pause ID for this same stop.
    pub fn take_pause_frames(&self, timeout: Duration) -> Option<Vec<Value>> {
        self.wait_for_pause(timeout, true)
    }

    fn wait_for_pause(&self, timeout: Duration, consume: bool) -> Option<Vec<Value>> {
        let deadline = Instant::now() + timeout;
        let mut g = self.session.state.lock().unwrap();
        while !g.paused && !g.closed && !g.detached && Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            let (next, res) = self.session.cv.wait_timeout(g, rem).unwrap();
            g = next;
            if res.timed_out() {
                break;
            }
        }
        if consume {
            g.unconsumed_pause = None;
        }
        g.active_pause.as_ref().map(|(_, frames)| frames.clone())
    }

    pub fn request_pause(&self, timeout: Duration) -> Result<Option<Vec<Value>>, String> {
        if self.arm_pause()? {
            return Ok(self.active_frames());
        }
        Ok(self.wait_until_paused(timeout))
    }

    pub fn step_or_continue(&self, action: &str, timeout: Duration) -> Result<(), String> {
        let normalized = match action {
            "continue" | "resume" => "continue",
            "step_over" | "stepOver" => "step_over",
            "step_into" | "stepInto" => "step_into",
            "step_out" | "stepOut" => "step_out",
            other => return Err(format!("unsupported debugger step action '{other}'")),
        };
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut g = self.session.state.lock().unwrap();
            if g.closed {
                return Err("target debugger is closed".into());
            }
            if !g.paused {
                return Err("target is not paused".into());
            }
            if g.step_waiter.is_some() || g.eval_waiter.is_some() {
                return Err("another debugger request is in progress".into());
            }
            let seq = g.pause_seq;
            let turn = g.turn_seq;
            g.step_waiter = Some((seq, turn, tx));
            g.cmd_queue.push_back(DebugCmd::Step {
                action: normalized.to_string(),
            });
            self.session.cv.notify_all();
        }
        rx.recv_timeout(timeout)
            .map_err(|_| format!("debugger {normalized} timed out"))?
    }

    pub fn eval_in_frame(
        &self,
        frame_index: u32,
        expression: &str,
        timeout: Duration,
    ) -> Result<Value, String> {
        if expression.trim().is_empty() {
            return Err("empty expression".into());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut g = self.session.state.lock().unwrap();
            if g.closed {
                return Err("target debugger is closed".into());
            }
            if !g.paused {
                return Err("target is not paused".into());
            }
            if g.eval_waiter.is_some() || g.step_waiter.is_some() {
                return Err("another frame evaluation is in progress".into());
            }
            g.eval_waiter = Some(tx);
            g.cmd_queue.push_back(DebugCmd::Eval {
                frame_index,
                expression: expression.to_string(),
            });
            self.session.cv.notify_all();
        }
        rx.recv_timeout(timeout)
            .map_err(|_| "debugger eval_in_frame timed out".to_string())?
    }

    /// Capture the full paused VM inspection snapshot: pause reason, all frames with
    /// scopes/variables, desired breakpoints and the live script inventory.
    pub fn snapshot(&self, timeout: Duration) -> Result<Value, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut g = self.session.state.lock().unwrap();
            if g.closed {
                return Err("target debugger is closed".into());
            }
            if !g.paused {
                return Err("target is not paused".into());
            }
            if g.eval_waiter.is_some() || g.step_waiter.is_some() {
                return Err("another debugger request is in progress".into());
            }
            g.eval_waiter = Some(tx);
            g.cmd_queue.push_back(DebugCmd::Snapshot);
            self.session.cv.notify_all();
        }
        rx.recv_timeout(timeout)
            .map_err(|_| "debugger snapshot timed out".to_string())?
    }

    /// Write a scope variable in the given paused frame through `Debugger.Environment.setVariable`.
    /// Only the paused target is affected; scopes are searched innermost-first and the written value is returned.
    pub fn set_variable_in_frame(
        &self,
        frame_index: u32,
        name: &str,
        value: &Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        if name.trim().is_empty() {
            return Err("empty variable name".into());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut g = self.session.state.lock().unwrap();
            if g.closed {
                return Err("target debugger is closed".into());
            }
            if !g.paused {
                return Err("target is not paused".into());
            }
            if g.eval_waiter.is_some() || g.step_waiter.is_some() {
                return Err("another debugger request is in progress".into());
            }
            g.eval_waiter = Some(tx);
            g.cmd_queue.push_back(DebugCmd::SetVariable {
                frame_index,
                name: name.to_string(),
                value: value.clone(),
            });
            self.session.cv.notify_all();
        }
        rx.recv_timeout(timeout)
            .map_err(|_| "debugger set_variable timed out".to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wait_until_paused(control: &DebugControl) {
        for _ in 0..1000 {
            if control.is_paused() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("target did not pause");
    }

    #[test]
    fn snapshot_requires_paused_target() {
        let control = DebugControl::new(Arc::new(DebugSession::default()));
        let err = control
            .snapshot(Duration::from_millis(10))
            .expect_err("not paused");
        assert!(err.contains("not paused"), "{err}");
    }

    #[test]
    fn snapshot_round_trips_through_pause_exchange() {
        let session = Arc::new(DebugSession::default());
        let control = DebugControl::new(session.clone());
        let worker = {
            let session = session.clone();
            std::thread::spawn(move || {
                let cmd = session
                    .exchange_pause("breakpoint".into(), vec![json!({"frameId": "frame-0"})])
                    .expect("pause command");
                session.complete_eval(Ok(json!({
                    "reason": "breakpoint",
                    "frames": [{"frameId": "frame-0"}],
                    "breakpoints": [{"file": "app.js", "lines": [3]}],
                    "scripts": [{"url": "app.js"}],
                })));
                cmd
            })
        };
        wait_until_paused(&control);
        let snapshot = control
            .snapshot(Duration::from_secs(2))
            .expect("snapshot reply");
        let cmd = worker.join().expect("worker");
        assert!(cmd.to_json().unwrap().contains("\"op\":\"snapshot\""));
        assert_eq!(snapshot["reason"], "breakpoint");
        assert_eq!(snapshot["frames"][0]["frameId"], "frame-0");
        assert_eq!(snapshot["breakpoints"][0]["file"], "app.js");
    }

    #[test]
    fn set_variable_round_trips_and_rejects_empty_name() {
        let session = Arc::new(DebugSession::default());
        let control = DebugControl::new(session.clone());
        let worker = {
            let session = session.clone();
            std::thread::spawn(move || {
                let cmd = session
                    .exchange_pause("breakpoint".into(), vec![json!({"frameId": "frame-0"})])
                    .expect("pause command");
                session.complete_eval(Ok(json!({
                    "frameIndex": 0,
                    "name": "value",
                    "value": {"type": "number", "value": 12},
                })));
                cmd
            })
        };
        wait_until_paused(&control);
        let reply = control
            .set_variable_in_frame(0, "value", &json!(12), Duration::from_secs(2))
            .expect("set variable reply");
        let cmd = worker.join().expect("worker");
        let json_cmd = cmd.to_json().unwrap();
        assert!(json_cmd.contains("\"op\":\"set_variable\""), "{json_cmd}");
        assert!(json_cmd.contains("\"name\":\"value\""), "{json_cmd}");
        assert_eq!(reply["value"]["value"], 12);
        let err = control
            .set_variable_in_frame(0, "  ", &json!(1), Duration::from_millis(10))
            .expect_err("empty name");
        assert!(err.contains("empty variable name"), "{err}");
    }
}
