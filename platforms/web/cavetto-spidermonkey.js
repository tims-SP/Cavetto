// One session per generation. Compile the engine once and prepare a new VM
// before replacing the old generation on a successful full reload.
const script = new URL("./cavetto-spidermonkey-worker.js", import.meta.url);
let engine;

// Start compilation alongside GPUI. All application Workers receive the same
// compiled module and instantiate their own independent runtime and memory.
export function prepareEngine() {
  engine ??= WebAssembly.compileStreaming(fetch("/pkg/cavetto_spidermonkey.wasm"))
    .catch(error => {
      engine = undefined;
      throw error;
    });
  return engine;
}

async function prepare(url, deadline, wake) {
  const open = boot => openVM(boot, deadline);
  const response = await fetch(url, {cache: "no-store"});
  if (!response.ok) throw Error("Source bundle unavailable");
  const boot = await response.json();
  if (boot.feed) {
    const {foundation} = await import("./cavetto-foundation.js");
    return foundation(boot, open, wake);
  }
  return open(boot);
}

async function openVM(boot, deadline) {
  const module = await prepareEngine();
  const remaining = deadline - performance.now();
  if (remaining <= 0) throw Error("SpiderMonkey initialization deadline exceeded");
  const reader = JSON.parse(boot.manifest).artifact_id.startsWith("feed-reader:");
  const mailbox = new SharedArrayBuffer(4 + (reader ? 8 << 20 : 1 << 20));
  const worker = new Worker(script, {type: "module"});
  const size = new Int32Array(mailbox, 0, 1);
  function turn(send, timeout) {
    return new Promise((resolve, reject) => {
      const fail = message => {
        clearTimeout(timer);
        worker.terminate();
        reject(Error(message));
      };
      const timer = setTimeout(() => fail("SpiderMonkey execution deadline exceeded"), timeout);
      worker.onerror = e => fail(e.message);
      worker.onmessage = ({data}) => {
        clearTimeout(timer);
        if (data.error) fail(data.error);
        else resolve(data);
      };
      send();
    });
  }
  const initial = await turn(() => worker.postMessage({module, boot, mailbox}), remaining);
  return {
    initial,
    close: () => worker.terminate(),
    dispatch(events) {
      const bytes = new TextEncoder().encode(JSON.stringify(events) + "\n");
      if (bytes.byteLength > mailbox.byteLength - 4) throw Error("Input batch too large");
      return turn(() => {
        new Uint8Array(mailbox, 4).set(bytes);
        Atomics.store(size, 0, bytes.byteLength);
        Atomics.notify(size, 0);
      }, 5000);
    },
  };
}

export class SpiderMonkeyWorker {
  #vm;
  #revision;
  #queue = Promise.resolve();
  #queued = 0;
  #pending;

  // Reuse the command queue so a progress update never races a VM turn.
  // At most one pending notification per generation. Each reads the newest
  // snapshot, including a terminal result that arrived while detached.
  #wake(owner) {
    if (owner !== this.#vm || this.#pending === owner) return;
    this.#pending = owner;
    this.#queue = this.#queue.then(async () => {
      if (this.#pending === owner) this.#pending = undefined;
      if (this.#vm !== owner) return;
      const turn = await owner.poll();
      if (turn) this.#emit(turn);
    }).catch(error => this.onerror(error));
  }

  #emit(turn) {
    for (const batchJson of turn.batches) this.onmessage({data:{type:"emit", batchJson}});
    this.#revision = turn.revision;
  }

  postMessage(command) {
    if (this.#queued >= 32) {
      this.onmessage({data: {type:"cmd_result", id:command.id, ok:false, error:"Worker queue full"}});
      return;
    }
    // Include time spent queued. Never swap in a prepared VM after the
    // command deadline and leave the bridge on an older generation.
    const expires = performance.now() + 30000;
    this.#queued++;
    this.#queue = this.#queue.then(() => this.#handle(command, expires)).catch(error => {
      if (command.type === "init") this.onerror(error);
      else this.onmessage({data: {type:"cmd_result", id:command.id, ok:false, error:error.message}});
    }).finally(() => { this.#queued--; });
  }

  async #handle({type, id, sourceUrl, events}, expires) {
    const send = data => this.onmessage({data});
    let turn;
    if (type === "init" || type === "hot_reload") {
      if (this.#vm?.saving?.()) throw Error("Save in progress");
      const next = await prepare(sourceUrl, expires, () => this.#wake(next));
      if (type === "hot_reload" && performance.now() > expires) {
        next.close();
        throw Error("Application reload preparation timed out");
      }
      if (this.#vm) {
        this.#vm.close();
        send({type:"reset_scene"});
      }
      this.#vm = next;
      turn = next.initial;
    } else if (type === "dispatch_events") {
      if (events.some(event => event.scene_revision !== this.#revision)) {
        throw Error("Stale input revision");
      }
      turn = await this.#vm.dispatch(events);
    } else {
      throw Error(`Unsupported SpiderMonkey Worker command: ${type}`);
    }
    this.#emit(turn);
    const proof = {engine: turn.engine, instances:turn.instances ?? 1, storage:turn.storage, nodes: turn.nodes, revision: turn.revision};
    if (type === "init") send({type:"ready", proof, debuggerSupported:false});
    else send({type:"cmd_result", id, ok:true, data:{proof}});
  }
}
