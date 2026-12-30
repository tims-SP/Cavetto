// One session per generation. Compile the engine once and prepare a new VM
// before replacing the old generation on a successful full reload.
import * as localFiles from "./cavetto-local-file.js";
import {capabilityReplyLimit, hasWasiCommandExports} from "./cavetto-wasi.js";
const script = new URL("./cavetto-spidermonkey-worker.js", import.meta.url);
let engine;

// This credential belongs to the local page. It is never placed in a URL,
// the application boot record, the public ready file or a Worker message.
export async function previewRequest(path, options = {}) {
  const token = document.querySelector('meta[name="cavetto-page"]')?.content;
  if (!token || !path.startsWith("/bridge/")) throw Error("Missing Web Preview session");
  const headers = new Headers(options.headers);
  headers.set("X-Cavetto-Page", token);
  const url = new URL(path, location.href);
  if (url.origin !== location.origin || !url.pathname.startsWith("/bridge/")) {
    throw Error("Invalid Web Preview request");
  }
  const response = await fetch(url, {...options, headers, redirect:"error"});
  if (!response.ok) {
    const message = (await response.text()).slice(0, 300);
    const error = Error("Web Preview request rejected (" + response.status + ") " + message);
    error.status = response.status;
    throw error;
  }
  return response;
}

// Start compilation alongside Rune. All application Workers receive the same
// compiled module and instantiate their own independent runtime and memory.
function compileEngine() {
  const controller = new AbortController();
  const entry = {cancellable:controller, waiting:0};
  entry.module = WebAssembly.compileStreaming(fetch("/pkg/cavetto_spidermonkey.wasm", {signal:controller.signal}))
    .then(module => {
      if (!hasWasiCommandExports(module)) throw Error("Expected a SpiderMonkey WASI command with _start and memory");
      entry.cancellable = undefined;
      return module;
    })
    .catch(error => {
      if (engine === entry) engine = undefined;
      throw error;
    });
  return entry;
}

export function prepareEngine(signal) {
  if (signal?.aborted) return Promise.reject(signal.reason);
  const entry = engine ??= compileEngine();
  // Preview may prewarm the module without a deadline. That caller still
  // needs the download even if all deadline-bound VM turns have expired.
  if (!signal) {
    entry.cancellable = undefined;
    return entry.module;
  }
  if (entry.cancellable) entry.waiting++;
  return new Promise((resolve, reject) => {
    const cancel = () => {
      reject(signal.reason);
      if (entry.cancellable && --entry.waiting === 0 && engine === entry) {
        engine = undefined;
        entry.cancellable.abort();
      }
    };
    signal.addEventListener("abort", cancel, {once:true});
    entry.module.then(resolve, reject).finally(() => signal.removeEventListener("abort", cancel));
  });
}

// Only the embedding page chooses the source of packages and Reader data.
// An application manifest and Worker messages cannot select another host.
const previewResources = {
  localSavePreview:true,
  canSelectFeed: ["127.0.0.1", "localhost", "[::1]"].includes(location.hostname) &&
    ["http:", "https:"].includes(location.protocol),
  async bundle(name, signal) {
    const response = await previewRequest("/bridge/source?bundle=dist/" + name, {cache:"no-store", signal});
    return response.json();
  },
  canSelectOpml:true,
  async previewOpml(text, catalog, signal) {
    const response=await previewRequest("/bridge/feed/opml", {method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({text,catalog}),credentials:"omit",cache:"no-store",signal});
    return response.json();
  },
  async exportOpml(catalog, name, signal) {
    const response=await previewRequest("/bridge/feed/opml-export", {method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({catalog,name}),credentials:"omit",cache:"no-store",signal});
    return response.json();
  },
  async parseFeed(text, signal) {
    const response = await previewRequest("/bridge/feed/parse", {
      method:"POST", headers:{"Content-Type":"application/xml"}, body:text,
      credentials:"omit", cache:"no-store", signal,
    });
    return response.json();
  },
};

// One counter per host, including a candidate while the old generation is
// still live. Count only WASI stdin buffers, including their length words.
class Mailboxes {
  limitBytes = Number.MAX_SAFE_INTEGER;
  reservedBytes = 0;
  peakBytes = 0;

  allocate(bytes, name) {
    if (bytes > this.limitBytes - this.reservedBytes) {
      throw Error("Worker mailbox budget exceeded for " + (name || "application"));
    }
    const buffer = new SharedArrayBuffer(bytes);
    this.reservedBytes += buffer.byteLength;
    this.peakBytes = Math.max(this.peakBytes, this.reservedBytes);
    return buffer;
  }
}

function remainingPreparation(deadline) {
  const remaining = Math.ceil(deadline - performance.now());
  if (remaining <= 0) throw new Error("Preview preparation expired in the Worker queue");
  return remaining;
}

async function prepare(url, deadline, wake, validate, candidate, media, resources, mailboxes) {
  const remaining = remainingPreparation(deadline);
  const boot = resources ? await resources.open(AbortSignal.timeout(remaining)) :
    candidate ?? await (await previewRequest(url, {
    cache:"no-store", signal:AbortSignal.timeout(remaining),
  })).json();
  if (boot.feed) {
    const {foundation} = await import("./cavetto-foundation.js");
    // Initial providers share the generation deadline. Opening a new Shell
    // after startup is a separate operation with its own bounded turn.
    let starting = true;
    const open = (bundle, options) => {
      // The workspace cannot close providers it hasn't received yet. Let
      // page retirement cancel their first turn as well as the bundle reads.
      const signal = resources?.providerSignal?.(options?.signal) ?? options?.signal;
      return openVM(bundle, starting ? deadline : performance.now() + 8000, mailboxes, {
        provider:true, signal, installedPicker:resources && !starting ? options?.installedPicker : undefined,
        // Only Preview loads providers through the bridge's Node selection.
        timerWake:resources || boot.installation ? undefined : wake,
      });
    };
    const workspace = await foundation(boot, open, wake, validate, resources ?? previewResources, localFiles, media);
    starting = false;
    return workspace;
  }
  return openVM(boot, deadline, mailboxes, {wake, timerWake:resources ? undefined : wake});
}

// Only the trusted coordinator holds the project ticket. The VM sends
// projected key/value arguments and cannot select a project or installation.
async function projectRequest(path, ticket, body, signal) {
  const response = await previewRequest("/bridge/project/" + path, {
    method:"POST",
    headers:{"Content-Type":"application/json"},
    body:JSON.stringify({ticket, ...body}),
    signal,
  });
  return response.json();
}

// A completed Node turn describes its next deadline, never an interval.
// An alarm only requests a poll. The VM's owner serializes the actual turn
// with input, picker delivery, reload and any outstanding capability reply.
function nodeClock(wake, signal) {
  let enabled = false, alarm, next;
  function cancel() {
    if (alarm !== undefined) clearTimeout(alarm);
    alarm = undefined;
  }
  function arm() {
    cancel();
    if (!enabled || !next || signal.aborted) return;
    const entry = next;
    const remaining = () => entry.delay - (performance.now() - entry.start);
    // HTML timers have a signed 32-bit delay. Retain the original deadline
    // across long waits, early callbacks and time spent off the surface.
    const pending = setTimeout(() => {
      if (!enabled || signal.aborted || entry !== next || alarm !== pending) return;
      alarm = undefined;
      if (remaining() > 0) return arm();
      entry.ready = true;
      wake();
    }, Math.max(0, Math.min(0x7fffffff, Math.ceil(remaining()))));
    alarm = pending;
  }
  signal.addEventListener("abort", cancel, {once:true});
  return {
    enable(value) {
      if (enabled === value) return;
      enabled = value;
      if (next) next.ready = false;
      arm();
    },
    suspend() {
      const replaced = enabled && !signal.aborted && next !== undefined;
      cancel();
      next = undefined;
      return replaced;
    },
    update(delay, replaced = false) {
      const ready = replaced && delay === 0 && enabled && !signal.aborted;
      next = delay === undefined ? undefined : {delay, start:performance.now(), ready};
      if (ready) wake();
      else arm();
    },
    take() {
      if (!enabled || signal.aborted || !next?.ready) return false;
      next = undefined;
      return true;
    },
  };
}

async function openVM(boot, deadline, mailboxes, {provider = false, wake, timerWake, signal, installedPicker}) {
  function remaining() {
    const ms = Math.ceil(deadline - performance.now());
    if (ms <= 0) throw Error("SpiderMonkey initialization deadline exceeded");
    return ms;
  }
  // Other callers can still use the shared compile after this turn expires.
  const timeout = AbortSignal.timeout(remaining());
  const module = await prepareEngine(signal ? AbortSignal.any([signal, timeout]) : timeout);
  signal?.throwIfAborted();
  const startup = remaining();
  // The verified, fixed Foundation providers have different state bounds.
  // An independently loaded project may not select a larger mailbox by name.
  const manifest = provider || typeof boot.manifest === "string" ? JSON.parse(boot.manifest) : null;
  const name = provider ? manifest.artifact_id.split(":")[0] : "";
  const {projectTicket, projectPicker, installedStorage, ...application} = boot;
  const maySelect = projectTicket && !provider && projectPicker?.protocol === 1 &&
    typeof projectPicker.appId === "string" && projectPicker.appId &&
    ["127.0.0.1","localhost","[::1]"].includes(location.hostname);
  // Only the verified release manager can supply this host-side session.
  // Never accept a grant supplied in a bundle or a Preview command.
  if (Object.hasOwn(boot, "picker")) throw Error("Unexpected picker grant");
  if (installedPicker) {
    const {grant, request, wake, current, signal} = installedPicker;
    if (!provider || projectTicket || projectPicker || grant?.protocol !== 1 ||
        !Number.isSafeInteger(grant.scope?.generation) || grant.scope.generation < 1 ||
        grant.scope.id !== name || typeof request !== "function" || typeof wake !== "function" ||
        typeof current !== "function" || !(signal instanceof AbortSignal) || signal.aborted) {
      throw Error("Invalid installed picker session");
    }
    application.picker = grant;
  }
  const megabytes = maySelect || installedPicker || name === "feed-reader" || name === "books" ? 8 : name === "images" ? 4 : 1;
  const lifetime = new AbortController();
  // Only the Preview coordinator can supply timerWake. Installed grants,
  // signed packages and a Worker reply cannot opt a VM into Node.
  const clock = timerWake && !boot.installation && !installedPicker && !installedStorage &&
    manifest && Object.hasOwn(manifest, "node_compat") && manifest.node_compat === true
    ? nodeClock(timerWake, lifetime.signal) : undefined;
  const inputLimit = megabytes << 20;
  let mailbox = mailboxes.allocate(Int32Array.BYTES_PER_ELEMENT + inputLimit, name);
  let worker, size;
  const close = reason => {
    if (lifetime.signal.aborted) return;
    lifetime.abort(reason);
    try {
      if (worker) {
        worker.onmessage = worker.onerror = null;
        worker.terminate();
      }
    } finally {
      mailboxes.reservedBytes -= mailbox.byteLength;
      // Stopped providers retain their identity, but no reference to stdin.
      worker = size = mailbox = null;
    }
  };
  const encode = payload => new TextEncoder().encode(JSON.stringify(payload) + "\n");
  function post(bytes) {
    if (bytes.byteLength > inputLimit) throw Error("Input batch too large");
    new Uint8Array(mailbox, size.byteLength).set(bytes);
    Atomics.store(size, 0, bytes.byteLength);
    Atomics.notify(size, 0);
  }
  async function capability(request) {
    // The signed-app lease is host-only. A VM receives the projected
    // get/set reply, never the lease or any development ticket.
    if (provider && !projectTicket && typeof installedStorage === "function") {
      try { return await installedStorage(request, lifetime.signal); }
      catch { return {status:"error"}; }
    }
    if (!projectTicket || request.id !== "storage.app" || !["get", "set"].includes(request.action)) {
      return {status:"denied", error:"Capability unavailable in this application"};
    }
    try {
      const reply = await projectRequest("storage", projectTicket,
        {action:request.action, args:request.args},
        AbortSignal.any([lifetime.signal, AbortSignal.timeout(3000)]));
      return reply;
    } catch (error) {
      return {status:"error", error:String(error)};
    }
  }
  // Untrusted error fields must never throw during string conversion and
  // strand the current turn after its timer has been cleared.
  const fail = message => close(new Error(
    typeof message === "string" && message ? message : "Invalid SpiderMonkey Worker response"));
  const invalidResponse = () => fail();
  // Protocol failures, WASI exits and application exceptions all use error.
  // A terminal record cannot identify which one occurred.
  const exited = data => {
    if (!data || typeof data !== "object" || Array.isArray(data) ||
        Object.keys(data).length !== 1 || !Object.hasOwn(data, "error")) return invalidResponse();
    fail(data.error);
  };
  function afterTurn({data}) {
    // After the reply the command must block on stdin. Only a terminal
    // error is expected here, and any other message also retires the VM.
    if (worker?.onmessage !== afterTurn) return;
    exited(data);
  }
  function turn(send, timeout, expiresAt, devTurn = false) {
    if (lifetime.signal.aborted) return Promise.reject(Error("Application Worker stopped. Reload the preview."));
    // A nested provider can also be asked for state by its workspace.
    // Never replace a Node turn's receiver while it awaits a capability.
    if (clock && worker.onmessage && worker.onmessage !== afterTurn) {
      return Promise.reject(Error("SpiderMonkey Worker turn already in progress"));
    }
    const now = performance.now();
    const turnDeadline = Math.min(now + timeout, Number.isFinite(expiresAt) ? expiresAt : Infinity);
    if (now >= turnDeadline) return Promise.reject(new Error("Worker command expired in the queue"));
    const delay = Math.ceil(turnDeadline - now);
    // Preserve a displaced alarm's scheduling opportunity only if the
    // reply still reports a due timer. A timer poll already consumed next.
    const replacedAlarm = clock?.suspend();
    return new Promise((resolve, reject) => {
      // A provider can be retired while its Worker is still waiting on stdin.
      // Closing detaches the Worker, so no response will settle that turn.
      const expire = () => fail("SpiderMonkey execution deadline exceeded");
      const timer = setTimeout(expire, delay);
      function current() {
        if (lifetime.signal.aborted || worker.onmessage !== receive) return false;
        // A message or capability completion may run before the timeout task.
        if (performance.now() < turnDeadline) return true;
        expire();
        return false;
      }
      const stopped = () => {
        clearTimeout(timer);
        reject(lifetime.signal.reason);
      };
      lifetime.signal.addEventListener("abort", stopped, {once:true});
      let awaitingCapability = false;
      async function receive({data}) {
        if (!current()) return;
        if (!data || typeof data !== "object" || Array.isArray(data)) return invalidResponse();
        if ("error" in data) return exited(data);
        // A development exception can end this turn while its capability is
        // pending. Detaching receive below makes current() discard that reply.
        if (awaitingCapability && !Object.hasOwn(data, "dev_error")) return invalidResponse();
        if ("dev_error" in data && (!devTurn || typeof data.dev_error !== "string" ||
            "reply" in data || "capability" in data)) return invalidResponse();
        if ("capability" in data) {
          if (Object.keys(data).length !== 1 || !data.capability ||
              typeof data.capability !== "object" || Array.isArray(data.capability)) return invalidResponse();
          // The same Worker thread is blocked in WASI stdin. Only a complete
          // reply wakes it. Leave the original turn deadline in force.
          awaitingCapability = true;
          try {
            const capabilityReply = await capability(data.capability);
            if (!current()) return;
            const bytes = encode({capabilityReply});
            if (bytes.byteLength > capabilityReplyLimit) return invalidResponse();
            post(bytes);
            awaitingCapability = false;
          } catch (error) {
            if (current()) fail(String(error));
          }
          return;
        }
        // SpiderMonkey stringifies thrown values. Even throw "" is a failed turn.
        const devError = data.dev_error === "" ? "SpiderMonkey development command failed" : data.dev_error;
        const localBatches = Array.isArray(data.batches) && data.batches.every(Array.isArray);
        if (devError && "batches" in data && !localBatches) return invalidResponse();
        if (!devError && !localBatches) {
          return fail("Application Workers may only submit local mutation batches");
        }
        if (Object.hasOwn(data, "timerDelayMs")) {
          if (!clock || !localBatches || !Number.isSafeInteger(data.timerDelayMs) ||
              data.timerDelayMs < 0) return invalidResponse();
          clock.update(data.timerDelayMs, replacedAlarm);
        }
        worker.onmessage = afterTurn;
        clearTimeout(timer);
        lifetime.signal.removeEventListener("abort", stopped);
        if (devError) reject(Error(devError));
        else resolve(data);
      }
      worker.onmessage = receive;
      try {
        send();
      } catch (error) {
        fail(String(error));
      }
    });
  }
  let initial, picker;
  // The package dialog can close while the Worker is waiting for its first
  // turn. Its startup deadline must never retire an established editor.
  const cancel = () => close(signal.reason);
  signal?.addEventListener("abort", cancel, {once:true});
  try {
    size = new Int32Array(mailbox, 0, 1);
    worker = new Worker(script, {type: "module"});
    worker.onerror = e => fail(e.message);
    worker.addEventListener("messageerror", invalidResponse, {signal:lifetime.signal});
    initial = await turn(() => worker.postMessage({module, boot:application, mailbox}), startup, deadline);
    // The reply can have settled the turn just before startup was cancelled.
    // Never return a provider whose mailbox was retired during that handoff.
    lifetime.signal.throwIfAborted();
    if (maySelect && initial.pickerProtocol !== 1) {
      throw Error("Update the Web Preview kit. This application requires a file picker Worker.");
    }
    if (installedPicker) {
      if (initial.installedPickerProtocol !== 1) throw Error("Installed picker protocol unavailable");
      picker = localFiles.projectPicker(name + " · v" + installedPicker.grant.version,
        installedPicker.request, installedPicker.wake,
        AbortSignal.any([lifetime.signal, installedPicker.signal]), installedPicker.current);
    } else if (maySelect) {
      picker = localFiles.projectPicker(projectPicker.appId,
        (body, signal) => projectRequest("picker", projectTicket, body, signal), wake, lifetime.signal);
    }
  } catch (error) {
    close(error);
    throw error;
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
  let active = !!installedPicker;
  return {
    initial,
    close,
    signal:lifetime.signal,
    enableTimers:clock?.enable,
    fitsMailbox:payload => encode(payload).byteLength <= inputLimit,
    activate:projectTicket ? async () => {
      for (let attempt = 0; ; attempt++) {
        try {
          const result = await projectRequest("activate", projectTicket,
            picker ? {pickerProtocol: 1} : {},
            AbortSignal.any([lifetime.signal, AbortSignal.timeout(1200)]));
          if (!result.ok) throw Error("Preview project activation rejected");
          active = true;
          return;
        } catch (error) {
          // A dropped response may follow a successful activation. Retry the
          // same ticket once, never ask for a different project or ticket.
          if (attempt || lifetime.signal.aborted || !["TypeError", "TimeoutError"].includes(error.name)) {
            throw error;
          }
        }
      }
    } : undefined,
    send(payload, timeout = 5000, expiresAt, devTurn = false) {
      return turn(() => post(encode(payload)), timeout, expiresAt, devTurn);
    },
    async dispatch(events, gesture) {
      if (!picker || !active || !gesture?.()) return this.send(events, 5000);
      const result = await this.send(installedPicker
        ? {picker_events:events, picker_generation:installedPicker.grant.scope.generation}
        : {picker_events:events}, 5000);
      picker.accept(result.reply);
      return result;
    },
    async poll() {
      const message = picker && picker.next();
      if (!message) return clock?.take() ? this.send({timer_wake:true}) : null;
      try {
        // The selection may have queued behind newer events in the same
        // window. Recheck the installation before sending any document text.
        if (installedPicker && (!await installedPicker.current() ||
            lifetime.signal.aborted || installedPicker.signal.aborted)) throw Error("Picker retired");
        const turn = await this.send({message});
        if (turn.reply === "true") return turn;
      } catch {
        // A receiver exception may quote the document. Never relay it to the HUD.
      }
      throw Error("The app could not receive the document selection.");
    },
  };
}

export class SpiderMonkeyWorker {
  #mailboxes = new Mailboxes();
  #vm;
  #epoch = Symbol();
  #revision;
  #queue = Promise.resolve();
  #queued = 0;
  #pending;
  #validate;
  #media;

  #resources;
  #closing;
  #discard;

  constructor(validate, media, resources) {
    this.#resources = resources;
    this.#validate = validate;
    this.#media = media;
  }

  // The Preview controller's lifetime also covers idle and pending alarms.
  // Retire the owner immediately, even if a hot-reload candidate is pending.
  closePreview() {
    if (this.#resources) throw Error("Not a Preview");
    if (this.#closing) return;
    this.#closing = Promise.resolve();
    const owner = this.#vm;
    this.#vm = undefined;
    owner?.close();
  }

  // Only the static site owns a single workspace for this instance's lifetime.
  // Disconnect it now so a late provider wake cannot start another poll.
  // Keep the writer lock until both close and any in-flight turn finish.
  closeWorkspace() {
    if (!this.#resources) throw Error("Not a static workspace");
    if (!this.#closing) {
      const owner = this.#vm;
      this.#vm = undefined;
      this.#closing = Promise.resolve().then(() => owner?.close())
        .finally(() => this.#queue).then(() => this.#discard);
    }
    return this.#closing;
  }

  // Host-only admission policy. Lowering the limit never evicts a live app.
  // Neither an application manifest nor a reload command sets this value.
  setMailboxLimit(bytes) {
    if (!Number.isSafeInteger(bytes) || bytes < 0) throw RangeError("Invalid mailbox byte limit");
    this.#mailboxes.limitBytes = bytes;
  }

  get mailboxUsage() {
    return {...this.#mailboxes};
  }

  mediaFrame() {
    this.#vm?.mediaFrame?.();
  }

  revokeMedia() {
    if (!this.#media?.supported) return;
    this.#media.supported = false;
    this.#vm?.revokeMedia?.();
  }

  // Reuse the command queue so a progress update never races a VM turn.
  // At most one pending notification per generation. Each reads the newest
  // snapshot, including a terminal result that arrived while detached.
  #wake(owner) {
    if (owner !== this.#vm || this.#pending === owner) return;
    this.#pending = owner;
    this.#queue = this.#queue.then(async () => {
      if (this.#pending === owner) this.#pending = undefined;
      if (this.#vm !== owner) return;
      const turn = await owner.poll().catch(async error => {
        if (!await this.#recover(owner, error)) throw error;
        this.#send({type:"provider_stopped"});
      });
      if (turn && owner === this.#vm) this.#emit(turn);
    }).catch(error => {
      if (this.#closing || owner !== this.#vm) return;
      // A failed asynchronous publication must not create a stream of
      // further timer turns against an uncommitted scene.
      owner.enableTimers?.(false);
      this.onerror(error);
    });
  }

  async #recover(owner, error) {
    if (!this.#resources || this.#closing || owner !== this.#vm) return false;
    const turn = await owner.recoverStopped?.(error);
    if (!turn) return false;
    this.#emit(turn);
    return true;
  }

  // Closing drains pending work for the writer lock. Completed turns
  // must no longer notify the page or advance its input revision.
  #send(data) {
    if (!this.#closing) this.onmessage({data});
  }

  #emit(turn) {
    if (this.#closing) return;
    for (const batchJson of turn.batches) this.#send({type:"emit", batchJson});
    if (Array.isArray(turn.inspector)) {
      for (const [moduleId, value] of turn.inspector) {
        this.#send({type:"inspector", payloadJson:JSON.stringify({moduleId, value})});
      }
    }
    if (!this.#closing) {
      this.#revision = turn.revision;
      // Preparing, validating or activating a candidate never runs its timers.
      this.#vm?.enableTimers?.(true);
    }
  }

  postMessage(command) {
    if (this.#closing) return;
    if (this.#queued >= 32) {
      this.#send({type:"cmd_result", id:command.id, ok:false, error:"Worker queue full"});
      return;
    }
    // Include time spent queued. Never swap in a prepared VM after the
    // command deadline and leave the bridge on an older generation.
    const budget = command.type === "hot_reload" && Number.isFinite(command.prepareUntilMs)
      ? Math.min(30000, command.prepareUntilMs - Date.now()) : 30000;
    const expires = Math.min(performance.now() + budget,
      Number.isFinite(command.expiresAt) ? command.expiresAt : Infinity);
    const epoch = this.#epoch;
    this.#queued++;
    this.#queue = this.#queue.then(() => this.#handle(command, expires, epoch)).catch(error => {
      if (this.#closing) return;
      if (command.type === "init") this.onerror(error);
      else this.#send({type:"cmd_result", id:command.id, ok:false, error:error.message ?? String(error)});
    }).finally(() => { this.#queued--; });
  }

  async #handle(command, expires, epoch) {
    if (this.#closing) return;
    const {type, id, sourceUrl} = command;
    if (this.#resources && type !== "dispatch_events" && !(type === "init" && !this.#vm)) {
      throw new Error("UNSUPPORTED_CAPABILITY: this page only accepts application input");
    }
    function checkQueueDeadline() {
      if (Number.isFinite(command.expiresAt) && performance.now() >= command.expiresAt) {
        throw new Error("Worker command expired in the queue");
      }
    }
    checkQueueDeadline();
    // Only lifecycle commands can target a new VM. Provider IDs, storage
    // actions and even an identical scene revision belong to the old one.
    if (type !== "init" && type !== "hot_reload" && epoch !== this.#epoch) {
      throw Error(type === "dispatch_events" ? "Stale input revision" : "Stale Worker generation");
    }
    let turn;
    let payloadData;
    if (type === "init" || type === "hot_reload") {
      // The bridge allows extra time for activation. An expired preparation
      // must not checkpoint the live workspace during that grace period.
      remainingPreparation(expires);
      if (this.#vm?.saving?.()) throw Error("Save in progress");
      await this.#vm?.checkpoint?.();
      if (this.#closing) return;
      // A provider may finish work during preparation or activation. Queue
      // one poll only after the candidate has become the live generation.
      let owner, wakePending = false;
      const wake = () => {
        if (owner) this.#wake(owner);
        else wakePending = true;
      };
      const next = await prepare(sourceUrl, expires, wake, this.#validate,
        command.candidate, this.#media, this.#resources, this.#mailboxes);
      try {
        if (this.#closing) throw Error("Workspace retired");
        this.#validate(next.initial.batches, true);
        // Activation commits the project ticket. A successful acknowledgement
        // must still install that generation if preparation time has elapsed.
        if (performance.now() >= expires) {
          throw Error(type === "init" ? "Application initialization timed out" : "Application reload preparation timed out");
        }
        await next.activate?.();
        if (this.#closing) throw Error("Workspace retired");
        if (this.#vm) {
          // Mark the swap before a synchronous host callback can queue input.
          // A committed project ticket has already revoked the old generation.
          const previousEpoch = this.#epoch;
          this.#epoch = Symbol();
          if (next.activate) this.#vm.close();
          try {
            this.#send({type:"reset_scene"});
          } catch (error) {
            if (!next.activate) this.#epoch = previousEpoch;
            throw error;
          }
          if (!next.activate) this.#vm?.close();
          if (this.#closing) throw Error("Workspace retired");
        }
      } catch (error) {
        if (this.#resources) {
          // Init errors settle the queue via onerror. The writer also needs
          // the outcome of closing the workspace that never became active.
          this.#discard = Promise.resolve().then(() => next.close());
          await this.#discard;
        } else next.close();
        throw error;
      }
      this.#vm = owner = next;
      if (wakePending) this.#wake(next);
      turn = next.initial;
    } else if (type === "dispatch_events") {
      if (!this.#vm) throw Error("Worker not initialized");
      const events = command.resolveInput ? command.resolveInput() : command.events;
      if (events.some(event => event.scene_revision !== this.#revision)) {
        throw Error("Stale input revision");
      }
      // Resolving a local input can spend the remaining queue budget. The
      // bridge also supplies its own wall-clock deadline for control input.
      checkQueueDeadline();
      if (Number.isFinite(command.dispatchUntilMs) && Date.now() >= command.dispatchUntilMs) {
        throw new Error("Stale Web input command");
      }
      // Once dispatched, the app may already have changed state. Each VM
      // turn keeps its execution limit, including later independent polls.
      try {
        turn = await this.#vm.dispatch(events, command.gesture);
      } catch (error) {
        if (!await this.#recover(this.#vm, error)) throw error;
        return this.#send({type:"cmd_result", id, ok:false, error:error.message, providerStopped:true});
      }
    } else if (
      type === "read_providers" ||
      type === "edit_provider" ||
      type === "dispatch_store_action" ||
      type === "install_host_override" ||
      type === "remove_host_override"
    ) {
      if (!this.#vm?.send) throw Error(`Unsupported SpiderMonkey Worker command: ${type}`);
      const argument =
        type === "read_providers"
          ? command.providerId ?? null
          : type === "edit_provider"
            ? { providerId: command.providerId, field: command.field, value: command.value }
            : type === "dispatch_store_action"
              ? { storeId: command.storeId ?? "default", action: command.action }
              : type === "install_host_override"
                ? command.config ?? {}
                : { id: command.overrideId ?? command.id ?? "" };
      turn = await this.#vm.send({ dev_call: type, argument }, 8000, command.expiresAt, true);
      payloadData = turn.reply ? JSON.parse(turn.reply) : {};
    } else if (type === "eval_source" || type === "apply_hmr_module") {
      if (!this.#vm?.send) throw Error(`Unsupported SpiderMonkey Worker command: ${type}`);
      turn = await this.#vm.send(
        {
          eval_source: String(command.source || ""),
          url: String(sourceUrl || "cavetto://dev-eval.js"),
        },
        10000, command.expiresAt, true
      );
      payloadData = { ok: true, raw: turn.reply };
    } else if (type === "storage_usage") {
      if (this.#vm?.storageUsage) {
        payloadData = await this.#vm.storageUsage();
        this.#send({ type: "cmd_result", id, ok: true, data: payloadData });
        return;
      }
      throw Error("UNSUPPORTED_CAPABILITY: storage.usage requires an active Foundation workspace");
    } else if (type === "storage_cleanup") {
      if (this.#vm?.storageCleanup) {
        const res = await this.#vm.storageCleanup(command.scope, command.app);
        turn = res.turn;
        payloadData = res.receipt;
      } else {
        throw Error("UNSUPPORTED_CAPABILITY: storage.cleanup requires an active Foundation workspace");
      }
    } else {
      throw Error(`Unsupported SpiderMonkey Worker command: ${type}`);
    }
    try {
      this.#emit(turn);
    } catch (error) {
      // Match a failed wake publication. Only a committed scene can arm
      // these clocks again, even if the VM replied with an immediate timer.
      this.#vm?.enableTimers?.(false);
      throw error;
    }
    const proof = {engine: turn.engine, instances:turn.instances ?? 1, storage:turn.storage, nodes: turn.nodes, revision: turn.revision};
    if (type === "init") this.#send({type:"ready", proof, debuggerSupported:false});
    else this.#send({type:"cmd_result", id, ok:true, data: payloadData !== undefined ? payloadData : {proof}});
  }
}
