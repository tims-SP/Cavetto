//! Prebundled worker entries run in separate, interruptible SpiderMonkey contexts.
//! The generation owns both bounded channels and joins every child on retirement.
use super::{
    node_io::{Metrics, TaskReference, Wake},
    spidermonkey::{Completed, Input, Worker},
};
use anyhow::{anyhow, bail, Context, Result};
use mozjs::rust::JSEngineHandle;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, TryRecvError},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

mod mailbox;
pub(crate) use mailbox::{Receiver, Sender};

// Preserve ordering with normal messages without interpreting user data as
// a broadcast subscription or a lock request.
pub(crate) enum Inbox {
    Message(String),
    Packet(ClonePacket),
    Service(String),
    Descendants,
}

// Every descendant of one application generation uses the same immutable
// bundle table, monotonically allocated thread IDs and four Worker slots.
struct Family {
    entries: BTreeMap<String, String>,
    last_id: AtomicU64,
    active: AtomicUsize,
}

struct WorkerSlot(Arc<Family>);

impl Family {
    fn next_id(&self) -> Result<u64> {
        self.last_id
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| {
                (id < 9_007_199_254_740_991).then_some(id + 1)
            })
            .map(|id| id + 1)
            .map_err(|_| anyhow!("EAGAIN: worker id limit"))
    }

    fn reserve(self: &Arc<Self>) -> Result<WorkerSlot> {
        self.active
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < 4).then_some(count + 1)
            })
            .map_err(|_| anyhow!("EAGAIN: worker limit"))?;
        Ok(WorkerSlot(self.clone()))
    }
}

impl Drop for WorkerSlot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Child {
    // Released after the owner has joined, also on failed startup.
    _slot: WorkerSlot,
    loader: bool,
    deferred: VecDeque<Outgoing>,
    reference: TaskReference,
    tx: Option<Arc<Sender<Inbox>>>,
    rx: Option<Arc<Receiver<Outgoing>>>,
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    owner: Option<JoinHandle<Result<u8>>>,
}

fn wait_for_registration(
    rx: &Receiver<Outgoing>,
    deferred: &mut VecDeque<Outgoing>,
    key: u64,
) -> Result<Value> {
    let deadline = std::time::Instant::now() + Duration::from_millis(750);
    while deferred.len() < 128 {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let frame = rx.recv_timeout(left).map_err(|error| match error {
            mpsc::RecvTimeoutError::Timeout => {
                anyhow!("ERR_WORKER_INIT_FAILED: loader initialization timed out")
            }
            mpsc::RecvTimeoutError::Disconnected => {
                anyhow!("ERR_WORKER_INIT_FAILED: loader closed")
            }
        })?;
        if let Outgoing::Frame(value) = &frame {
            if value[0] == "message" && value[1]["id"] == key {
                return Ok(value[1].clone());
            }
        }
        deferred.push_back(frame);
    }
    bail!("ENOBUFS: pending loader events");
}

impl Child {
    fn cancel(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.tx.take();
        self.rx.take();
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.cancel();
        if let Some(owner) = self.owner.take() {
            // The generation is gone, so there is no JS error recipient.
            if owner.join().is_err() {
                eprintln!("Node worker owner panicked during shutdown");
            }
        }
    }
}

/// Only the application's virtual environment is shared. A lock covers one
/// operation, never a JS callback, a channel wait or thread shutdown.
#[derive(Default)]
pub(crate) struct SharedEnvironment(Mutex<Vec<(String, String)>>);

impl SharedEnvironment {
    pub(crate) fn access(&self, request: &Value) -> Result<Value> {
        let mut entries = self
            .0
            .lock()
            .map_err(|_| anyhow!("EIO: worker environment"))?;
        let key = || request[1].as_str().context("EINVAL: environment key");
        match request[0].as_str() {
            Some("get") => {
                let name = key()?;
                Ok(json!(entries
                    .iter()
                    .find(|(k, _)| k == name)
                    .map(|(_, v)| v)))
            }
            Some("snapshot") => Ok(json!(*entries)),
            Some("keys") => Ok(json!(entries.iter().map(|(k, _)| k).collect::<Vec<_>>())),
            Some("delete") => {
                let name = key()?;
                entries.retain(|(k, _)| k != name);
                Ok(Value::Null)
            }
            Some("set") => {
                let name = key()?;
                let value = request[2].as_str().context("EINVAL: environment value")?;
                if let Some((_, old)) = entries.iter_mut().find(|(k, _)| k == name) {
                    value.clone_into(old);
                } else {
                    entries.push((name.to_owned(), value.to_owned()));
                }
                Ok(Value::Null)
            }
            _ => bail!("EINVAL: environment operation"),
        }
    }
}

pub(super) struct Threads {
    #[cfg(target_os = "linux")]
    pub(super) entry: Option<Arc<super::node_io::WorkerEntry>>,
    metrics: Arc<Metrics>,
    engine: JSEngineHandle,
    family: Arc<Family>,
    children: BTreeMap<u64, Child>,
    // At most 4 workers × 16 events. Packets outlive an exit collected
    // in the same poll, but never the owning application generation.
    packets: Vec<Option<(u64, ClonePacket)>>,
    environment: Option<Arc<SharedEnvironment>>,
    broadcast_ref: Option<TaskReference>,
    wake: Arc<Wake>,
}

use super::spidermonkey::worker_data::{ClonePacket, Init, Outgoing};

impl Drop for Threads {
    fn drop(&mut self) {
        // Disconnect every child before any owner join can block. Each VM
        // owns its descendant table and repeats the same cancellation on
        // shutdown, even if no further JS service turn can run.
        for child in self.children.values_mut() {
            child.cancel();
        }
    }
}

impl Threads {
    pub fn new(
        engine: JSEngineHandle,
        source: &str,
        wake: Arc<Wake>,
        metrics: Arc<Metrics>,
    ) -> Result<Self> {
        // Only parse the digest-checked build banner. JS never hands the host code.
        let entries = match source.strip_prefix("// cavetto-workers ") {
            Some(body) => {
                let line = body.lines().next().context("missing worker entries")?;
                if line.len() > 8 << 20 {
                    bail!("worker bundle exceeds budget");
                }
                serde_json::from_str(line).context("invalid worker entries")?
            }
            None => BTreeMap::new(),
        };
        Ok(Self {
            engine,
            family: Arc::new(Family {
                entries,
                last_id: AtomicU64::new(0),
                active: AtomicUsize::new(0),
            }),
            #[cfg(target_os = "linux")]
            entry: None,
            metrics,
            children: BTreeMap::new(),
            packets: Vec::new(),
            environment: None,
            broadcast_ref: None,
            wake,
        })
    }

    fn descendants(
        &self,
        inbox: &Arc<Sender<Inbox>>,
        environment: Option<Arc<SharedEnvironment>>,
    ) -> Self {
        // A descendant wakes only its direct owner. The callback cannot keep
        // the owner's receiver alive after its parent drops the last sender.
        let wake = Arc::new(Wake::default());
        let target = Arc::downgrade(inbox);
        wake.attach(move || {
            if let Some(target) = target.upgrade() {
                // A full FIFO already wakes the owner. The pending Wake bit
                // stays set until the owner polls it, including if JS drains
                // all of those packets synchronously in its current turn.
                let _ = target.try_send(Inbox::Descendants);
            }
        });
        Self {
            engine: self.engine.clone(),
            family: self.family.clone(),
            #[cfg(target_os = "linux")]
            entry: None,
            metrics: Arc::default(),
            children: BTreeMap::new(),
            packets: Vec::new(),
            environment,
            broadcast_ref: None,
            wake,
        }
    }

    pub(crate) fn descendant_op(
        &mut self,
        request: &Value,
        packet: Option<ClonePacket>,
        crypto: &super::node_crypto::CryptoTable,
    ) -> Result<Value> {
        let op = request[0].as_str().context("EINVAL: worker operation")?;
        let args = &request[1];
        match op {
            "worker_poll" => {
                if !self.wake.take() {
                    return Ok(Value::Null);
                }
                let mut events = Vec::new();
                self.poll(&mut events);
                return Ok(Value::Array(events));
            }
            "worker_start" => {
                if args[1] == "cavetto:module-hooks"
                    || !args[3].as_array().is_some_and(Vec::is_empty)
                {
                    bail!("ERR_WORKER_UNSUPPORTED_OPERATION: nested loader or key transfer");
                }
            }
            "worker_next_id" | "worker_env" | "worker_service" | "worker_post_clone"
            | "worker_stop" | "worker_ref" => {}
            _ => bail!("ERR_WORKER_UNSUPPORTED_OPERATION: nested worker operation"),
        }
        self.op(op, args[0].as_u64().unwrap_or(0), args, packet, crypto)
    }

    pub fn op(
        &mut self,
        op: &str,
        id: u64,
        args: &Value,
        packet: Option<ClonePacket>,
        crypto: &super::node_crypto::CryptoTable,
    ) -> Result<Value> {
        let payload = |index: usize| {
            args[index]
                .as_str()
                .filter(|s| s.len() <= 262144)
                .map(str::to_owned)
                .context("EINVAL: worker message")
        };
        match op {
            "worker_next_id" => return Ok(json!(self.family.next_id()?)),
            "worker_env" => {
                if args[0] == "init" {
                    if self.environment.is_some() {
                        bail!("EALREADY: worker environment");
                    }
                    let entries: Vec<(String, String)> = serde_json::from_value(args[1].clone())?;
                    self.environment = Some(Arc::new(SharedEnvironment(Mutex::new(entries))));
                    return Ok(Value::Null);
                }
                return self
                    .environment
                    .as_ref()
                    .context("EINVAL: worker environment")?
                    .access(args);
            }
            "worker_start" => {
                let path = args[1].as_str().context("EINVAL: worker path")?;
                let source = self
                    .family
                    .entries
                    .get(path)
                    .context("ERR_WORKER_PATH: entry not bundled")?;
                if self.children.contains_key(&id) {
                    bail!("EAGAIN: worker limit");
                }
                let slot = self.family.reserve()?;
                let data = payload(2)?;
                let stack_size = worker_stack_size(&data)?;
                let source = source.clone();
                let engine = self.engine.clone();
                let wake = self.wake.clone();
                let (tx, incoming) = mailbox::channel(16);
                let (outgoing, rx) = mailbox::channel(128);
                let loader = path == "cavetto:module-hooks";
                let stop = Arc::new(AtomicBool::new(false));
                let ordinary = cfg!(target_os = "linux") && !loader;
                let environment = if args[4] == true {
                    Some(
                        self.environment
                            .clone()
                            .context("EINVAL: worker environment")?,
                    )
                } else {
                    None
                };
                let init = Init {
                    stopped: stop.clone(),
                    descendants: ordinary.then(|| self.descendants(&tx, environment.clone())),
                    timer_origin: ordinary.then(Instant::now),
                    #[cfg(feature = "node-compat")]
                    stack_size,
                    #[cfg(target_os = "linux")]
                    entry: self.entry.clone(),
                    #[cfg(target_os = "linux")]
                    wait: Arc::default(),
                    environment,
                    packet,
                    keys: crypto.worker_keys(&args[3]).map_err(anyhow::Error::msg)?,
                    sender: outgoing.clone(),
                    inbox: incoming.clone(),
                    wake: wake.clone(),
                };
                let stopped = stop.clone();
                let done = Arc::new(AtomicBool::new(false));
                let finished = done.clone();
                let owner = thread::Builder::new()
                    .name("cavetto-node-worker".into())
                    .spawn(move || {
                        let result = run_child(
                            init, engine, source, data, incoming, &outgoing, &stopped, &wake,
                        );
                        finished.store(true, Ordering::Release);
                        drop(outgoing);
                        wake.notify();
                        result
                    })
                    .context("start Node worker owner")?;
                self.children.insert(
                    id,
                    Child {
                        _slot: slot,
                        loader,
                        deferred: VecDeque::new(),
                        reference: TaskReference::new(&self.metrics),
                        tx: Some(tx),
                        rx: Some(rx),
                        stop,
                        done,
                        owner: Some(owner),
                    },
                );
            }
            "broadcast_ref" => {
                let active = args[1].as_bool().context("EINVAL: broadcast ref")?;
                if active && self.broadcast_ref.is_none() {
                    self.broadcast_ref = Some(TaskReference::new(&self.metrics));
                } else if !active {
                    self.broadcast_ref = None;
                }
            }
            "worker_loader_wait" => {
                // register() reports initialize errors to its caller synchronously.
                // Leave online, service and earlier import replies in FIFO order
                // for the ordinary event pump. Never execute guest code here.
                let key = args[1].as_u64().context("EINVAL: loader request")?;
                let child = self
                    .children
                    .get_mut(&id)
                    .filter(|child| child.loader)
                    .context("EINVAL: loader worker required")?;
                let rx = child.rx.as_ref().context("EPIPE: loader closed")?;
                return wait_for_registration(rx, &mut child.deferred, key);
            }
            "worker_ref" => {
                if let Some(child) = self.children.get_mut(&id) {
                    child
                        .reference
                        .set(args[1].as_bool().context("EINVAL: worker ref")?);
                }
            }
            "worker_post" | "worker_post_clone" | "worker_service" => {
                let service = op == "worker_service";
                let sent = if let Some(sender) = self.children.get(&id).and_then(|c| c.tx.as_ref())
                {
                    let item = if service {
                        Inbox::Service(payload(1)?)
                    } else if op == "worker_post_clone" {
                        Inbox::Packet(packet.context("EINVAL: missing worker clone")?)
                    } else {
                        // Preserve the explicit JSON route for older bundles.
                        Inbox::Message(payload(1)?)
                    };
                    match sender.try_send(item) {
                        Ok(()) => true,
                        Err(mpsc::TrySendError::Full(_)) => bail!("ENOBUFS: worker inbox full"),
                        Err(mpsc::TrySendError::Disconnected(_)) => false,
                    }
                } else {
                    false
                };
                if service || op == "worker_post_clone" {
                    return Ok(Value::Bool(sent));
                }
            }
            "worker_stop" => {
                if let Some(child) = self.children.get_mut(&id) {
                    child.cancel();
                    self.wake.notify();
                }
            }
            _ => bail!("ENOTSUP: worker operation"),
        }
        Ok(Value::Null)
    }

    pub fn take_port(&self, id: u64, port: i64) -> Option<ClonePacket> {
        let child = self.children.get(&id)?;
        if child.loader || !child.deferred.is_empty() {
            return None;
        }
        match child.rx.as_ref()?.take(port)? {
            Outgoing::Message(packet) => Some(packet),
            Outgoing::Frame(_) => unreachable!("only clone packets have port routes"),
        }
    }

    pub fn take_packet(&mut self, id: u64, slot: usize) -> Option<ClonePacket> {
        let item = self.packets.get_mut(slot)?;
        if item.as_ref()?.0 != id {
            return None;
        }
        item.take().map(|(_, packet)| packet)
    }

    pub fn poll(&mut self, out: &mut Vec<Value>) {
        // The bridge materializes the complete batch before calling any
        // application listener. Drop residues of an interrupted prior poll.
        self.packets.clear();
        self.children.retain(|&id, child| {
            if let Some(rx) = &child.rx {
                for index in 0..16 {
                    let next = child.deferred.pop_front().map_or_else(|| rx.try_recv(), Ok);
                    match next {
                        Ok(Outgoing::Frame(frame)) => out.push(json!(["worker", id, frame])),
                        Ok(Outgoing::Message(packet)) => {
                            let slot = self.packets.len();
                            let kind = if packet.port.is_some() {
                                "port_clone"
                            } else {
                                "clone"
                            };
                            self.packets.push(Some((id, packet)));
                            out.push(json!(["worker", id, [kind, slot]]));
                        }
                        Err(TryRecvError::Disconnected) => break,
                        Err(TryRecvError::Empty) => return true,
                    }
                    if index == 15 {
                        self.wake.notify();
                        return true;
                    }
                }
            } else if !child.done.load(Ordering::Acquire) {
                // A stop request must never wait for a running JS turn on the parent.
                return true;
            }
            let cancelled = child.stop.load(Ordering::Acquire);
            let mut code = u8::from(cancelled);
            if let Some(owner) = child.owner.take() {
                let result = owner
                    .join()
                    .unwrap_or_else(|_| Err(anyhow!("worker panicked")));
                if !cancelled {
                    match result {
                        Ok(status) => code = status,
                        Err(error) => {
                            out.push(json!(["worker", id, ["error", error.to_string()]]));
                            code = 1;
                        }
                    }
                }
            }
            out.push(json!(["worker", id, ["exit", code]]));
            false
        });
    }
}

/// Extract the portable stackSizeMb from the startup JSON and convert it to a
/// checked OS thread stack size. SpiderMonkey needs at least 1 MiB plus system
/// overhead, so the OS thread floor is 2 MiB; the default remains 4 MiB.
fn worker_stack_size(data: &str) -> Result<Option<usize>> {
    let value: Value = serde_json::from_str(data).context("decode worker startup")?;
    let Some(limits) = value.get("resourceLimits") else {
        return Ok(None);
    };
    let Some(stack) = limits.get("stackSizeMb") else {
        return Ok(None);
    };
    let mb = stack.as_f64().context("EINVAL: stackSizeMb")?;
    if !mb.is_finite() || mb <= 0.0 {
        bail!("EINVAL: stackSizeMb");
    }
    let bytes = mb * 1024.0 * 1024.0;
    if !bytes.is_finite() || bytes >= isize::MAX as f64 {
        bail!("EINVAL: stackSizeMb overflow");
    }
    let requested = bytes as usize;
    Ok(Some(requested.max(2 << 20)))
}

fn timer_delay(value: &Value, observed: Instant) -> Result<Option<Duration>> {
    if value.is_null() {
        return Ok(None);
    }
    let ms = value
        .as_f64()
        .filter(|n| (0.0..=i32::MAX as f64).contains(n))
        .context("invalid worker timer delay")?;
    // Account for decoding and forwarding any already-produced output.
    let delay = Duration::from_millis(ms.ceil() as u64);
    Ok(Some(delay.saturating_sub(observed.elapsed())))
}

fn next_input(
    incoming: &Receiver<Inbox>,
    delay: Option<Duration>,
    last_timer: &mut bool,
) -> Option<Option<Input>> {
    // A busy inbox must not starve an overdue timer. After firing one,
    // give queued messages first refusal, even for chained immediates.
    let message = match delay {
        None => Some(incoming.recv().ok()?),
        Some(wait) if wait.is_zero() && !*last_timer => None,
        Some(wait) => match incoming.recv_timeout(wait) {
            Ok(message) => Some(message),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        },
    };
    *last_timer = message.is_none();
    Some(Some(match message {
        None => Input::Call {
            name: c"__cavettoThreadTimer",
            argument: "null".into(),
        },
        Some(Inbox::Packet(packet)) => Input::WorkerMessage(packet),
        // No public callback for a wake hint. The next ThreadTake checks
        // readiness and applies the usual one-callback-per-turn scheduling.
        Some(Inbox::Descendants) => return Some(None),
        Some(Inbox::Message(argument)) => Input::Call {
            name: c"__cavettoThreadReceive",
            argument,
        },
        Some(Inbox::Service(argument)) => Input::Call {
            name: c"__cavettoThreadService",
            argument,
        },
    }))
}

fn run_child(
    init: Init,
    engine: JSEngineHandle,
    source: String,
    data: String,
    incoming: Arc<Receiver<Inbox>>,
    outgoing: &Sender<Outgoing>,
    stopped: &AtomicBool,
    wake: &Wake,
) -> Result<u8> {
    #[cfg(target_os = "linux")]
    let wait = init.wait.clone();
    let timers = init.timer_origin.is_some();
    let (worker, startup) = Worker::node_child(init, engine, source, Duration::from_secs(1))
        .map_err(anyhow::Error::msg)?;
    let send = |value| {
        outgoing
            .send(Outgoing::Frame(value))
            .map_err(|_| anyhow!("worker owner closed"))?;
        wake.notify();
        Ok::<_, anyhow::Error>(())
    };
    enum Turn {
        Returned(String),
        Exited(u8),
    }
    fn turn(completed: Completed) -> Result<Turn> {
        if let Some(code) = completed.exit_code {
            return Ok(Turn::Exited(code as u8));
        }
        completed
            .value
            .map(Turn::Returned)
            .map_err(anyhow::Error::msg)
    }
    // A terminal bootstrap has already closed the realm. Keep its exit
    // status instead of posting ThreadStart to a disconnected channel.
    if let Turn::Exited(code) = turn(startup)? {
        return Ok(code);
    }
    let call = |input| -> Result<Turn> {
        #[cfg(target_os = "linux")]
        wait.reset();
        let queued = worker
            .send(Default::default(), input, None)
            .map_err(anyhow::Error::msg)?;
        #[cfg(target_os = "linux")]
        let reply = worker.receive_with_wait(queued, || wait.elapsed());
        #[cfg(not(target_os = "linux"))]
        let reply = worker.receive(queued);
        turn(reply.map_err(anyhow::Error::msg)?)
    };
    send(json!(["online", null]))?;
    let mut pending = Some(Input::Call {
        name: c"__cavettoThreadStart",
        argument: data,
    });
    let mut checkpoint = None;
    let mut exiting = false;
    let mut last_timer = false;
    while !stopped.load(Ordering::Acquire) {
        if let Some(input) = pending.take() {
            // One timer callback per ordinary worker turn. Its Promise jobs
            // drain before the owner takes the next idle/deadline snapshot.
            if let Turn::Exited(code) = call(input)? {
                return Ok(code);
            }
            if stopped.load(Ordering::Acquire) {
                break;
            }
        }
        let result = match call(Input::Call {
            name: c"__cavettoThreadTake",
            argument: "null".into(),
        })? {
            Turn::Returned(result) => result,
            Turn::Exited(code) => return Ok(code),
        };
        if stopped.load(Ordering::Acquire) {
            break;
        }
        let observed = Instant::now();
        if result.len() > 1 << 20 {
            bail!("worker output exceeds budget");
        }
        let batch: Value = serde_json::from_str(&result).context("decode worker output")?;
        for message in batch["messages"]
            .as_array()
            .context("invalid worker output")?
        {
            send(json!(["message", message]))?;
        }
        if batch["done"] == true {
            return Ok(batch["exitCode"].as_u64().unwrap_or(0) as u8);
        }
        // Each natural exit notification can schedule jobs. Poll once after
        // each stage, in order, before sleeping for more service frames.
        if let Some(stage) = batch.get("checkpoint") {
            checkpoint = match (checkpoint, stage.as_str()) {
                // Previously bundled workers request a single turn with true.
                // They cannot start a second checkpoint before receiving input.
                (None, None) if stage == true => Some("legacy"),
                (None, Some("beforeExit")) => Some("beforeExit"),
                (Some("beforeExit"), Some("exit")) => Some("exit"),
                _ => bail!("unexpected worker exit checkpoint"),
            };
            exiting |= checkpoint == Some("exit");
            continue;
        }
        checkpoint = None;
        // Legacy bundles and loaders continue blocking solely on the inbox.
        // After exit, only outstanding service acknowledgements can be needed.
        let delay = if timers && !exiting {
            timer_delay(&batch["timerDelayMs"], observed)?
        } else {
            None
        };
        let Some(input) = next_input(&incoming, delay, &mut last_timer) else {
            break;
        };
        pending = input;
    }
    Ok(0)
}

#[cfg(test)]
mod environment_tests {
    use super::*;

    #[test]
    fn shared_variables_stay_in_one_application() -> Result<()> {
        let env = SharedEnvironment::default();
        let other = SharedEnvironment::default();
        env.access(&json!(["set", "a", "first"]))?;
        thread::scope(|scope| -> Result<()> {
            let child = scope.spawn(|| -> Result<()> {
                assert_eq!(env.access(&json!(["get", "a"]))?, "first");
                env.access(&json!(["set", "b", ""]))?;
                env.access(&json!(["set", "a", "second"]))?;
                Ok(())
            });
            child
                .join()
                .map_err(|_| anyhow!("environment thread panicked"))?
        })?;
        assert_eq!(env.access(&json!(["keys"]))?, json!(["a", "b"]));
        assert!(env.access(&json!(["set", "a", false])).is_err());
        assert_eq!(
            env.access(&json!(["snapshot"]))?,
            json!([["a", "second"], ["b", ""]])
        );
        assert_eq!(other.access(&json!(["get", "a"]))?, Value::Null);
        env.access(&json!(["delete", "a"]))?;
        assert_eq!(env.access(&json!(["keys"]))?, json!(["b"]));
        Ok(())
    }
}

#[cfg(test)]
mod loader_tests {
    use super::*;

    #[test]
    fn synchronous_registration_preserves_other_frames() -> Result<()> {
        let (tx, rx) = mailbox::channel(8);
        let mut deferred = VecDeque::new();
        let frames = [
            json!(["online", null]),
            json!(["message",{"id":1}]),
            json!(["service",{"id":2}]),
        ];
        for frame in &frames {
            tx.send(Outgoing::Frame(frame.clone())).unwrap();
        }
        tx.send(Outgoing::Frame(json!(["message",{"id":2,"ok":false}])))
            .unwrap();
        tx.send(Outgoing::Frame(json!(["message",{"id":3}])))
            .unwrap();
        drop(tx);
        assert_eq!(
            wait_for_registration(&rx, &mut deferred, 2)?,
            json!({"id":2,"ok":false})
        );
        let frame = |event: Outgoing| match event {
            Outgoing::Frame(value) => value,
            Outgoing::Message(_) => panic!("unexpected clone packet"),
        };
        assert_eq!(deferred.drain(..).map(frame).collect::<Vec<_>>(), frames);
        assert_eq!(frame(rx.try_recv()?), json!(["message",{"id":3}]));
        assert!(wait_for_registration(&rx, &mut deferred, 4).is_err());
        Ok(())
    }
}
