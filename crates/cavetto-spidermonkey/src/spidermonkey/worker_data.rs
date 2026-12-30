//! Native startup data and ordinary messages for prebundled Node workers. Serialized
//! buffers accepted here originate in SpiderMonkey, never in JSON.
//! Spec: docs/specs/node-compat.md
use super::*;
use crate::{
    node_binary::BinaryMetrics,
    node_crypto::{AsymEntry, CryptoTable},
    node_io::Wake,
    node_tasks::sqlite::Databases,
    node_threads::{Inbox, Receiver, Sender, SharedEnvironment, Threads},
};
use mozjs::rust::JSAutoStructuredCloneBufferWrapper;
use serde_json::{json, Value as Json};

const POLICY: js::CloneDataPolicy = js::CloneDataPolicy {
    allowIntraClusterClonableSharedObjects_: true,
    allowSharedMemoryObjects_: true,
};
const SCOPE: js::StructuredCloneScope = js::StructuredCloneScope::SameProcess;

// Unlike the startup path, ordinary messages cannot convey shared memory,
// leases or transferable native resources.
const MESSAGE_POLICY: js::CloneDataPolicy = js::CloneDataPolicy {
    allowIntraClusterClonableSharedObjects_: false,
    allowSharedMemoryObjects_: false,
};
pub(crate) const MESSAGE_LIMIT: usize = 65_536;

// Ordinary and startup packets are copied first. Detaching in the clone
// writer would consume the sender's buffers even on a full queue or a failed
// worker launch. The native call frame keeps each extra argument rooted
// through admission. No JS properties are read from a caller-owned array.
pub(super) struct BufferTransfers<'a>(&'a CallArgs, u32);

impl<'a> BufferTransfers<'a> {
    pub(super) fn check(
        cx: &mut JSContext,
        args: &'a CallArgs,
        mut budget: usize,
        first: u32,
    ) -> Option<Self> {
        if args.argc_ > first + 128 {
            return None;
        }
        for index in first..args.argc_ {
            let value = args.get(index).get();
            if !value.is_object() {
                return None;
            }
            rooted!(&in(cx) let object = value.to_object());
            if (first..index).any(|prior| args.get(prior).get().to_object() == object.get()) {
                return None;
            }
            // SAFETY: The callback and object root are live on the owning
            // thread. Only genuine, mutable, non-shared ArrayBuffers reach
            // the length and detach-key checks. No JS runs while probing the
            // pin. Restore only a pin acquired here, never an existing one.
            unsafe {
                let mut keyed = false;
                if !js::IsArrayBufferObject(object.get())
                    || js::IsDetachedArrayBufferObject(object.get())
                    || js::IsImmutableArrayBufferMaybeShared(object.get())
                    || !api::HasDefinedArrayBufferDetachKey(cx, object.handle(), &mut keyed)
                    || keyed
                {
                    return None;
                }
                budget = budget.checked_sub(js::GetArrayBufferByteLength(object.get()))?;
                if !js::PinArrayBufferOrViewLength(object.get(), true) {
                    return None;
                }
                js::PinArrayBufferOrViewLength(object.get(), false);
            }
        }
        Some(Self(args, first))
    }

    pub(super) fn detach(self, cx: &mut JSContext) -> Result<(), String> {
        for index in self.1..self.0.argc_ {
            rooted!(&in(cx) let object = self.0.get(index).get().to_object());
            // SAFETY: check validated the entire list on this same native
            // frame. Admission neither calls back into JS nor moves the input
            // objects to another realm. The receiver owns a separate packet.
            if !unsafe { api::DetachArrayBuffer(cx, object.handle()) } {
                return Err(exception(cx));
            }
        }
        Ok(())
    }
}

pub(super) fn port_id(args: &CallArgs, index: u32) -> Option<i64> {
    let value = args.get(index).get();
    if !value.is_number() {
        return None;
    }
    let id = value.to_number();
    (id != 0.0 && id.abs() <= 9_007_199_254_740_991.0 && id.fract() == 0.0).then_some(id as i64)
}

pub(crate) struct ClonePacket {
    data: JSAutoStructuredCloneBufferWrapper,
    message: bool,
    // Route metadata never comes from a property of a public message.
    pub(crate) port: Option<i64>,
}
// SAFETY: SpiderMonkey's SameProcess scope guarantees cross-thread move
// (not copy). This type has a single owner, no callbacks or JS handles,
// and is only constructed by JS_WriteStructuredClone below.
unsafe impl Send for ClonePacket {}

impl ClonePacket {
    pub(super) fn capture(cx: &mut JSContext, args: &CallArgs) -> Result<Self, String> {
        Self::write(cx, args, false, 262_144).map(|(packet, _)| packet)
    }

    pub(super) fn message(
        cx: &mut JSContext,
        args: &CallArgs,
        remaining: usize,
    ) -> Result<(Self, usize), String> {
        Self::write(cx, args, true, remaining.min(MESSAGE_LIMIT))
    }

    fn write(
        cx: &mut JSContext,
        args: &CallArgs,
        message: bool,
        limit: usize,
    ) -> Result<(Self, usize), String> {
        if limit == 0 {
            return Err("ENOBUFS: worker message".into());
        }
        rooted!(&in(cx) let no_transfer = UndefinedValue());
        // SAFETY: The native frame roots the input. A rooted undefined
        // transfer list ensures that this step cannot detach any buffer.
        unsafe {
            let buf = JSAutoStructuredCloneBufferWrapper::new(SCOPE, ptr::null());
            let data = &raw mut (*buf.as_raw_ptr()).data_;
            if !api::JS_WriteStructuredClone(
                cx,
                mozjs::rust::Handle::from_raw(args.get(1)),
                data,
                SCOPE,
                if message { &MESSAGE_POLICY } else { &POLICY },
                ptr::null(),
                ptr::null_mut(),
                no_transfer.handle(),
            ) {
                return Err(exception(cx));
            }
            let size = mozjs::glue::GetLengthOfJSStructuredCloneData(data);
            if size > limit {
                return Err(if message {
                    "ENOBUFS: worker message"
                } else {
                    "ENOBUFS: worker data"
                }
                .into());
            }
            Ok((
                Self {
                    data: buf,
                    message,
                    port: None,
                },
                size,
            ))
        }
    }

    // Only parentPort has unwrapped data. A present undefined value needs
    // a real { message: undefined } result distinct from an empty mailbox.
    fn read_entry(self, cx: &mut JSContext, args: &CallArgs) -> Result<(), String> {
        rooted!(&in(cx) let mut message = UndefinedValue());
        self.read(cx, message.handle_mut())?;
        // SAFETY: Both the newly allocated ordinary result and the decoded
        // value are rooted in the active realm until the return slot is set.
        unsafe {
            rooted!(&in(cx) let object = api::JS_NewPlainObject(cx));
            if object.get().is_null()
                || !api::JS_DefineProperty(
                    cx,
                    object.handle(),
                    c"message".as_ptr(),
                    message.handle(),
                    js::JSPROP_ENUMERATE as u32,
                )
            {
                return Err(exception(cx));
            }
            args.rval().set(mozjs::jsval::ObjectValue(object.get()));
        }
        Ok(())
    }

    pub(super) fn read(
        self,
        cx: &mut JSContext,
        out: mozjs::rust::MutableHandleValue,
    ) -> Result<(), String> {
        // SAFETY: Only the same-process writer above constructs these packets.
        // The move consumes this packet once, keeping its native data alive
        // until the receiving realm has rooted the result in the caller's slot.
        let ok = unsafe {
            api::JS_ReadStructuredClone(
                cx,
                &raw const (*self.data.as_raw_ptr()).data_,
                js::JS_STRUCTURED_CLONE_VERSION,
                SCOPE,
                out,
                if self.message {
                    &MESSAGE_POLICY
                } else {
                    &POLICY
                },
                ptr::null(),
                ptr::null_mut(),
            )
        };
        if !ok {
            return Err(exception(cx));
        }
        Ok(())
    }
}

// The variant, never any field inside a user message, selects the private
// control protocol. Both kinds share a single bounded FIFO.
pub(crate) enum Outgoing {
    Frame(Json),
    Message(ClonePacket),
}

pub(crate) struct Init {
    pub stopped: Arc<std::sync::atomic::AtomicBool>,
    pub descendants: Option<Threads>,
    pub timer_origin: Option<std::time::Instant>,
    #[cfg(feature = "node-compat")]
    pub stack_size: Option<usize>,
    #[cfg(target_os = "linux")]
    pub wait: Arc<crate::node_io::CommandWait>,
    #[cfg(target_os = "linux")]
    pub entry: Option<Arc<crate::node_io::WorkerEntry>>,
    pub environment: Option<Arc<SharedEnvironment>>,
    pub packet: Option<ClonePacket>,
    pub keys: Vec<AsymEntry>,
    pub sender: Arc<Sender<Outgoing>>,
    pub inbox: Arc<Receiver<Inbox>>,
    pub wake: Arc<Wake>,
}

pub(super) struct Child {
    stopped: Arc<std::sync::atomic::AtomicBool>,
    descendants: Option<RefCell<Threads>>,
    pub(super) timer_origin: Option<std::time::Instant>,
    #[cfg(target_os = "linux")]
    wait: Arc<crate::node_io::CommandWait>,
    #[cfg(target_os = "linux")]
    entry: Option<Arc<crate::node_io::WorkerEntry>>,
    environment: Option<Arc<SharedEnvironment>>,
    packet: RefCell<Option<ClonePacket>>,
    descriptors: Json,
    pub(super) crypto: RefCell<CryptoTable>,
    pub(super) databases: RefCell<Databases>,
    pub(super) metrics: Arc<BinaryMetrics>,
    sender: Arc<Sender<Outgoing>>,
    inbox: Arc<Receiver<Inbox>>,
    wake: Arc<Wake>,
}
impl Child {
    pub(super) fn descendants(&self) -> Result<&RefCell<Threads>, String> {
        if self.stopped.load(std::sync::atomic::Ordering::Acquire) {
            return Err("ECANCELED: worker stopped".into());
        }
        self.descendants
            .as_ref()
            .ok_or_else(|| "ERR_WORKER_UNSUPPORTED_OPERATION: no nested Worker provider".into())
    }

    pub(super) fn new(init: Init) -> Result<Self, String> {
        let metrics = Arc::new(BinaryMetrics::default());
        let mut table = CryptoTable::new(metrics.clone());
        let descriptors = table.adopt_worker_keys(init.keys)?;
        Ok(Self {
            timer_origin: init.timer_origin,
            #[cfg(target_os = "linux")]
            entry: init.entry,
            #[cfg(target_os = "linux")]
            wait: init.wait,
            environment: init.environment,
            packet: RefCell::new(init.packet),
            descriptors,
            crypto: RefCell::new(table),
            databases: RefCell::default(),
            metrics,
            stopped: init.stopped,
            descendants: init.descendants.map(RefCell::new),
            sender: init.sender,
            inbox: init.inbox,
            wake: init.wake,
        })
    }
}

pub(super) unsafe extern "C" fn clock(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    fn read(state: &State, _: &mut JSContext, args: &CallArgs) -> Result<(), String> {
        let start = state
            .child
            .as_ref()
            .and_then(|child| child.timer_origin)
            .ok_or("worker timer clock unavailable")?;
        args.rval()
            .set(mozjs::jsval::DoubleValue(start.elapsed().as_secs_f64() * 1000.0));
        Ok(())
    }
    // SAFETY: JSAPI supplies a live native frame on the worker's owner thread.
    unsafe { callback(cx, argc, vp, read) }
}

pub(super) unsafe extern "C" fn control(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    // SAFETY: JSAPI provides the live call frame; callback catches all panics.
    unsafe { callback(cx, argc, vp, handle) }
}

fn handle(state: &State, cx: &mut JSContext, args: &CallArgs) -> Result<(), String> {
    let child = state.child.as_ref().ok_or("not a worker")?;
    let op = string_arg(cx, args, 0)?;
    if op.starts_with('[') {
        return super::node_request(state, cx, args, &op);
    }
    // SAFETY: The output slot remains rooted throughout the native call.
    let rval = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
    match op.as_str() {
        #[cfg(target_os = "linux")]
        "entry_spawn_sync" => {
            let response = if let Some(entry) = &child.entry {
                let message = string_arg(cx, args, 1)?;
                let request: Json = serde_json::from_str(&message).map_err(|e| e.to_string())?;
                entry.spawn_sync(&request, &child.wait)
            } else {
                json!({"error":"EACCES"})
            };
            if !parse_json(cx, &response.to_string(), rval) {
                return Err("cannot decode worker process result".into());
            }
        }
        "env" => {
            let environment = child
                .environment
                .as_ref()
                .ok_or("EACCES: worker environment")?;
            let message = string_arg(cx, args, 1)?;
            let request: Json = serde_json::from_str(&message).map_err(|e| e.to_string())?;
            let response = environment.access(&request).map_err(|e| e.to_string())?;
            if !parse_json(cx, &response.to_string(), rval) {
                return Err("cannot decode worker environment".into());
            }
        }
        "cpu" => {
            #[cfg(target_os = "linux")]
            {
                use nix::sys::resource::{getrusage, UsageWho};
                use nix::sys::time::TimeValLike;
                let usage =
                    getrusage(UsageWho::RUSAGE_THREAD).map_err(|e| format!("getrusage: {e}"))?;
                let response = json!({
                    "kind": "cpu",
                    "user": usage.user_time().num_microseconds(),
                    "system": usage.system_time().num_microseconds(),
                });
                if !parse_json(cx, &response.to_string(), rval) {
                    return Err("cannot decode worker cpu usage".into());
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                return Err("ENOTSUP: worker.cpuUsage() is not available on this platform".into());
            }
        }
        "receive" => {
            let endpoint = if args.argc_ < 2 || args.get(1).get().is_undefined() {
                0
            } else {
                port_id(args, 1).ok_or("EINVAL: port ticket")?
            };
            if child.timer_origin.is_some()
                && !child.stopped.load(std::sync::atomic::Ordering::Acquire)
            {
                if let Some(Inbox::Packet(packet)) = child.inbox.take(endpoint) {
                    return if endpoint == 0 {
                        packet.read_entry(cx, args)
                    } else {
                        packet.read(cx, rval)
                    };
                }
            }
            args.rval().set(UndefinedValue());
        }
        "buffers" => {
            let packet = child
                .packet
                .borrow_mut()
                .take()
                .ok_or("worker data already consumed")?;
            packet.read(cx, rval)?;
        }
        "keys" => {
            if !parse_json(cx, &child.descriptors.to_string(), rval) {
                return Err("cannot decode worker key metadata".into());
            }
        }
        "post_clone" | "post_port_clone" => {
            let remaining = node_id(args, 2)
                .filter(|&size| size <= 262_144)
                .ok_or("EINVAL: worker outbox budget")?;
            let (mut packet, size) = match ClonePacket::message(cx, args, remaining as usize) {
                Ok(message) => message,
                Err(error) if error.starts_with("ENOBUFS:") => {
                    args.rval().set(mozjs::jsval::Int32Value(-2));
                    return Ok(());
                }
                Err(error) => return Err(error),
            };
            let mut first = 3;
            if op == "post_port_clone" {
                // Older bundles supplied the endpoint only inside the
                // envelope. Reserve a route they can deliver asynchronously.
                packet.port = Some(if args.argc_ > 3 && args.get(3).get().is_number() {
                    first = 4;
                    port_id(args, 3).ok_or("EINVAL: port ticket")?
                } else {
                    i64::MIN
                });
            }
            let Some(transfers) = BufferTransfers::check(cx, args, MESSAGE_LIMIT, first) else {
                // A rejected list is a catchable DataCloneError in the caller.
                args.rval().set(mozjs::jsval::Int32Value(-1));
                return Ok(());
            };
            if child.sender.try_send(Outgoing::Message(packet)).is_err() {
                args.rval().set(mozjs::jsval::Int32Value(-2));
                return Ok(());
            }
            transfers.detach(cx)?;
            child.wake.notify();
            // Charge only successfully enqueued messages to this turn.
            args.rval().set(mozjs::jsval::Int32Value(size as i32));
        }
        "post" | "service" => {
            let kind = if op == "service" {
                "service"
            } else {
                "message"
            };
            let msg = string_arg(cx, args, 1)?;
            if msg.len() > 262144 {
                args.rval().set(mozjs::jsval::BooleanValue(false));
                return Ok(());
            }
            let value: Json = serde_json::from_str(&msg).map_err(|e| e.to_string())?;
            let sent = child
                .sender
                .try_send(Outgoing::Frame(json!([kind, value])))
                .is_ok();
            args.rval().set(mozjs::jsval::BooleanValue(sent));
            if sent {
                child.wake.notify();
            }
        }
        _ => return Err("unknown worker operation".into()),
    }
    Ok(())
}
