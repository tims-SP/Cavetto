//! Prebundled worker entries run in separate, interruptible SpiderMonkey contexts.
//! The generation owns both bounded channels and joins every child on retirement.
use super::{
    node_io::{Metrics, TaskReference, Wake},
    spidermonkey::{Input, Worker},
};
use anyhow::{anyhow, bail, Context, Result};
use mozjs::rust::JSEngineHandle;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

// Preserve ordering with normal messages without interpreting user data as
// a broadcast subscription or a lock request.
enum Inbox {
    Message(String),
    Service(String),
}

struct Child {
    reference: TaskReference,
    tx: Option<SyncSender<Inbox>>,
    rx: Option<Receiver<Value>>,
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    owner: Option<JoinHandle<Result<()>>>,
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

pub(super) struct Threads {
    metrics: Arc<Metrics>,
    engine: JSEngineHandle,
    entries: BTreeMap<String, String>,
    children: BTreeMap<u64, Child>,
    broadcast_ref: Option<TaskReference>,
    wake: Arc<Wake>,
}

use super::spidermonkey::worker_data::{ClonePacket, Init};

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
            entries,
            metrics,
            children: BTreeMap::new(),
            broadcast_ref: None,
            wake,
        })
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
            "worker_start" => {
                let path = args[1].as_str().context("EINVAL: worker path")?;
                let source = self
                    .entries
                    .get(path)
                    .context("ERR_WORKER_PATH: entry not bundled")?;
                if self.children.len() >= 4 || self.children.contains_key(&id) {
                    bail!("EAGAIN: worker limit");
                }
                let data = payload(2)?;
                let source = source.clone();
                let engine = self.engine.clone();
                let wake = self.wake.clone();
                let (tx, incoming) = mpsc::sync_channel(16);
                let (outgoing, rx) = mpsc::sync_channel(128);
                let init = Init {
                    packet,
                    keys: crypto.worker_keys(&args[3]).map_err(anyhow::Error::msg)?,
                    sender: outgoing.clone(),
                    wake: wake.clone(),
                };
                let stop = Arc::new(AtomicBool::new(false));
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
            "worker_ref" => {
                if let Some(child) = self.children.get_mut(&id) {
                    child
                        .reference
                        .set(args[1].as_bool().context("EINVAL: worker ref")?);
                }
            }
            "worker_post" | "worker_service" => {
                let service = op == "worker_service";
                let sent = if let Some(sender) = self.children.get(&id).and_then(|c| c.tx.as_ref())
                {
                    let text = payload(1)?;
                    let item = if service {
                        Inbox::Service(text)
                    } else {
                        Inbox::Message(text)
                    };
                    match sender.try_send(item) {
                        Ok(()) => true,
                        Err(mpsc::TrySendError::Full(_)) => bail!("ENOBUFS: worker inbox full"),
                        Err(mpsc::TrySendError::Disconnected(_)) => false,
                    }
                } else {
                    false
                };
                if service {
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

    pub fn poll(&mut self, out: &mut Vec<Value>) {
        self.children.retain(|&id, child| {
            if let Some(rx) = &child.rx {
                for index in 0..16 {
                    match rx.try_recv() {
                        Ok(message) => out.push(json!(["worker", id, message])),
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
                if let Err(error) = result {
                    if !cancelled {
                        out.push(json!(["worker", id, ["error", error.to_string()]]));
                    }
                    code = 1;
                }
            }
            out.push(json!(["worker", id, ["exit", code]]));
            false
        });
    }
}

fn run_child(
    init: Init,
    engine: JSEngineHandle,
    source: String,
    data: String,
    incoming: Receiver<Inbox>,
    outgoing: &SyncSender<Value>,
    stopped: &AtomicBool,
    wake: &Wake,
) -> Result<()> {
    let worker = Worker::node_child(init, engine, source, Duration::from_secs(1))
        .map_err(anyhow::Error::msg)?;
    let send = |value| {
        outgoing.send(value).context("worker owner closed")?;
        wake.notify();
        Ok::<_, anyhow::Error>(())
    };
    let call = |name, argument| {
        let started = worker
            .send(Default::default(), Input::Call { name, argument })
            .map_err(anyhow::Error::msg)?;
        worker
            .receive(started)
            .map_err(anyhow::Error::msg)?
            .value
            .map_err(anyhow::Error::msg)
    };
    send(json!(["online", null]))?;
    call(c"__cavettoThreadStart", data)?;
    while !stopped.load(Ordering::Acquire) {
        let result = call(c"__cavettoThreadTake", "null".into())?;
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
            break;
        }
        let Ok(message) = incoming.recv() else { break };
        match message {
            Inbox::Message(value) => call(c"__cavettoThreadReceive", value)?,
            Inbox::Service(value) => call(c"__cavettoThreadService", value)?,
        };
    }
    Ok(())
}
