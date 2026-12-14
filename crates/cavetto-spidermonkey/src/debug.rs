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
    #[allow(dead_code)]
    Detach,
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
            DebugCmd::Detach => None,
        }
    }
}

struct DebugInner {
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

    pub(crate) fn snapshot_sync_inputs(&self) -> (Vec<(String, u32)>, bool) {
        let mut g = self.state.lock().unwrap();
        let pause_now = g.pause_requested;
        g.pause_requested = false;
        self.pause_flag.store(false, Ordering::Release);
        (g.breakpoints.clone(), pause_now)
    }

    pub(crate) fn finish_turn(&self) {
        let waiter = {
            let mut g = self.state.lock().unwrap();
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
        if g.closed {
            return None;
        }
        if !g.paused {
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
            if g.closed {
                g.paused = false;
                g.active_pause = None;
                if let Some(tx) = g.eval_waiter.take() {
                    let _ = tx.send(Err("debugger detached".into()));
                }
                if let Some((_, _, tx)) = g.step_waiter.take() {
                    let _ = tx.send(Ok(()));
                }
                self.cv.notify_all();
                return None;
            }
            if let Some(cmd) = g.cmd_queue.pop_front() {
                if matches!(cmd, DebugCmd::Step { .. } | DebugCmd::Detach) {
                    g.paused = false;
                    g.active_pause = None;
                    if let Some(tx) = g.eval_waiter.take() {
                        let _ = tx.send(Err("resumed before eval completed".into()));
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
            g = self.cv.wait(g).unwrap();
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

    pub(crate) fn detach(&self) {
        let (eval_w, step_w) = {
            let mut g = self.state.lock().unwrap();
            g.closed = true;
            g.paused = false;
            g.active_pause = None;
            g.cmd_queue.clear();
            (g.eval_waiter.take(), g.step_waiter.take())
        };
        self.pause_flag.store(false, Ordering::Release);
        if let Some(tx) = eval_w {
            let _ = tx.send(Err("debugger detached".into()));
        }
        if let Some((_, _, tx)) = step_w {
            let _ = tx.send(Ok(()));
        }
        self.cv.notify_all();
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
        let deadline = Instant::now() + timeout;
        let mut g = self.session.state.lock().unwrap();
        while !g.paused && !g.closed && Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            let (next, res) = self.session.cv.wait_timeout(g, rem).unwrap();
            g = next;
            if res.timed_out() {
                break;
            }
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
            let seq = g.pause_seq;
            let turn = g.turn_seq;
            g.step_waiter = Some((seq, turn, tx));
            g.cmd_queue.push_back(DebugCmd::Step {
                action: normalized.to_string(),
            });
            self.session.cv.notify_all();
        }
        if normalized == "continue" {
            let mut g = self.session.state.lock().unwrap();
            let deadline = Instant::now() + timeout;
            while g.paused && !g.closed && Instant::now() < deadline {
                let rem = deadline.saturating_duration_since(Instant::now());
                let (next, res) = self.session.cv.wait_timeout(g, rem).unwrap();
                g = next;
                if res.timed_out() {
                    break;
                }
            }
            return Ok(());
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
            if g.eval_waiter.is_some() {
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
}
