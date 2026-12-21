// Spec: docs/specs/node-compat.md
// Worker stdin/stdout/stderr transport over existing worker service frames.
// Private frame kinds are intercepted before service dispatch and child deliver.
// Flow control is credit based: a receiver only grants credit after its sink
// accepts the bytes, so a slow reader never causes silent data loss.

// Base64 expands 3 bytes to 4 characters, so a 24576-byte chunk becomes
// 32768 characters. The worker outbox caps JSON text at 262144 characters,
// which leaves room for the frame envelope and several in-flight chunks.
const MAX_CHUNK = 24576;
const MAX_QUEUED = 1048576;
const WINDOW = 73728;

export type StdioChannel = "stdin" | "stdout" | "stderr";

export interface StdioFrame {
  kind: "stdio";
  channel: StdioChannel;
  data?: string;
  end?: boolean;
  credit?: number;
}

interface Sink {
  pushChunk(data: Uint8Array): boolean;
  endStream(): void;
}

interface Queue {
  items: Uint8Array[];
  size: number;
  ended: boolean;
  paused: boolean;
}

interface Outbox {
  items: Uint8Array[];
  size: number;
  credit: number;
  ended: boolean;
  waiting: (() => void) | null;
}

function encode(data: Uint8Array): string {
  return Buffer.from(data.buffer, data.byteOffset, data.byteLength).toString("base64");
}

function decode(text: string): Uint8Array {
  const buffer = Buffer.from(text, "base64");
  return new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength);
}

function isStdioFrame(frame: unknown): frame is StdioFrame {
  if (typeof frame !== "object" || frame === null) return false;
  const f = frame as {kind?: unknown; channel?: unknown};
  return f.kind === "stdio" && (f.channel === "stdin" || f.channel === "stdout" || f.channel === "stderr");
}

/** Parent-side hub. */
class ParentStdio {
  #sinks = new Map<number, Map<StdioChannel, Sink>>();
  #queues = new Map<number, Map<StdioChannel, Queue>>();
  #outboxes = new Map<number, Map<StdioChannel, Outbox>>();
  #send: ((id: number, frame: StdioFrame) => void) | null = null;

  setSender(send: (id: number, frame: StdioFrame) => void) { this.#send = send; }

  attach(id: number, channel: StdioChannel, sink: Sink) {
    let map = this.#sinks.get(id);
    if (!map) { map = new Map(); this.#sinks.set(id, map); }
    map.set(channel, sink);
  }

  #outbox(id: number, channel: StdioChannel): Outbox {
    let map = this.#outboxes.get(id);
    if (!map) { map = new Map(); this.#outboxes.set(id, map); }
    let box = map.get(channel);
    if (!box) { box = {items: [], size: 0, credit: WINDOW, ended: false, waiting: null}; map.set(channel, box); }
    return box;
  }

  #pump(id: number, channel: StdioChannel, box: Outbox) {
    while (box.items.length && box.credit > 0) {
      const chunk = box.items[0]!;
      const take = Math.min(chunk.length, box.credit, MAX_CHUNK);
      const slice = chunk.subarray(0, take);
      if (take === chunk.length) box.items.shift();
      else box.items[0] = chunk.subarray(take);
      box.size -= take;
      box.credit -= take;
      this.#send?.(id, {kind: "stdio", channel, data: encode(slice)});
    }
    if (!box.items.length && box.ended) {
      box.ended = false;
      this.#send?.(id, {kind: "stdio", channel, end: true});
    }
    const waiting = box.waiting;
    if (waiting && box.size < MAX_QUEUED) { box.waiting = null; waiting(); }
  }

  /** Queue bytes for the worker; never drops data. Returns false when full. */
  send(id: number, channel: StdioChannel, data: Uint8Array): boolean {
    const box = this.#outbox(id, channel);
    if (box.size + data.length > MAX_QUEUED) return false;
    box.items.push(data.slice());
    box.size += data.length;
    this.#pump(id, channel, box);
    return true;
  }

  /** Register a callback fired once the outbox has room again. */
  onDrain(id: number, channel: StdioChannel, callback: () => void) {
    const box = this.#outbox(id, channel);
    if (box.size < MAX_QUEUED) { callback(); return; }
    box.waiting = callback;
  }

  end(id: number, channel: StdioChannel) {
    const box = this.#outbox(id, channel);
    box.ended = true;
    this.#pump(id, channel, box);
  }

  resume(id: number, channel: StdioChannel) {
    const queue = this.#queues.get(id)?.get(channel);
    if (!queue) return;
    queue.paused = false;
    this.#drain(id, channel, queue);
  }

  #drain(id: number, channel: StdioChannel, queue: Queue) {
    const sink = this.#sinks.get(id)?.get(channel);
    if (!sink || queue.paused) return;
    while (queue.items.length) {
      const chunk = queue.items[0]!;
      const ok = sink.pushChunk(chunk);
      queue.items.shift();
      queue.size -= chunk.length;
      this.#send?.(id, {kind: "stdio", channel, credit: chunk.length});
      if (!ok) { queue.paused = true; return; }
    }
    if (queue.ended) sink.endStream();
  }

  intercept(id: number, frame: unknown): boolean {
    if (!isStdioFrame(frame)) return false;
    const channel = frame.channel;
    if (channel === "stdin") {
      if (frame.credit !== undefined) {
        const box = this.#outbox(id, channel);
        box.credit += frame.credit;
        this.#pump(id, channel, box);
      }
      return true;
    }
    let map = this.#queues.get(id);
    if (!map) { map = new Map(); this.#queues.set(id, map); }
    let queue = map.get(channel);
    if (!queue) { queue = {items: [], size: 0, ended: false, paused: false}; map.set(channel, queue); }
    if (frame.end) { queue.ended = true; this.#drain(id, channel, queue); return true; }
    if (frame.data !== undefined) {
      const bytes = decode(frame.data);
      if (queue.size + bytes.length > MAX_QUEUED) {
        // Backpressure: hold the bytes and stop granting credit until drained.
        queue.items.push(bytes);
        queue.size += bytes.length;
        queue.paused = true;
        return true;
      }
      queue.items.push(bytes);
      queue.size += bytes.length;
      this.#drain(id, channel, queue);
    }
    return true;
  }

  close(id: number) {
    // The worker is gone: flush every byte still queued for the readable,
    // including data held back by a paused stream, then end it. No credits
    // are sent because nothing can consume them any more.
    const sinks = this.#sinks.get(id);
    const map = this.#queues.get(id);
    for (const channel of ["stdout", "stderr"] as const) {
      const sink = sinks?.get(channel);
      if (!sink) continue;
      const queue = map?.get(channel);
      if (queue) {
        queue.paused = false;
        while (queue.items.length) {
          const chunk = queue.items.shift()!;
          queue.size -= chunk.length;
          sink.pushChunk(chunk);
        }
        queue.ended = true;
      }
      sink.endStream();
    }
    this.#sinks.delete(id);
    this.#queues.delete(id);
    this.#outboxes.delete(id);
  }
}

/** Child-side hub. */
class ChildStdio {
  #sinks = new Map<StdioChannel, Sink>();
  #queues = new Map<StdioChannel, Queue>();
  #outboxes = new Map<StdioChannel, Outbox>();
  #send: ((frame: StdioFrame) => void) | null = null;
  #pending: StdioFrame[] = [];
  #stdinEnabled = false;
  #stdinEnded = false;
  #stdinWaiting = false;

  setSender(send: (frame: StdioFrame) => void) {
    this.#send = send;
    for (const frame of this.#pending) send(frame);
    this.#pending = [];
  }

  attachChild(channel: StdioChannel, sink: Sink) { this.#sinks.set(channel, sink); }

  /** Called once the worker input arrives, before any stdio frame is sent. */
  setStdinEnabled(enabled: boolean) {
    this.#stdinEnabled = enabled;
    if (!enabled) {
      // No stdin stream exists in this worker: end the parent's input at once.
      this.#stdinEnded = true;
      this.#emit({kind: "stdio", channel: "stdin", end: true});
    }
  }

  /** True while the worker is consuming stdin and waiting for end-of-input. */
  stdinWaiting(): boolean {
    return this.#stdinEnabled && !this.#stdinEnded && this.#stdinWaiting;
  }

  /** Bytes still queued for the parent on stdout/stderr. */
  pendingOutput(): number {
    let total = 0;
    for (const channel of ["stdout", "stderr"] as const) {
      const box = this.#outboxes.get(channel);
      if (box) total += box.size;
    }
    return total;
  }

  #emit(frame: StdioFrame) {
    if (this.#send) this.#send(frame); else this.#pending.push(frame);
  }

  #outbox(channel: StdioChannel): Outbox {
    let box = this.#outboxes.get(channel);
    if (!box) { box = {items: [], size: 0, credit: WINDOW, ended: false, waiting: null}; this.#outboxes.set(channel, box); }
    return box;
  }

  #pump(channel: StdioChannel, box: Outbox) {
    while (box.items.length && box.credit > 0) {
      const chunk = box.items[0]!;
      const take = Math.min(chunk.length, box.credit, MAX_CHUNK);
      const slice = chunk.subarray(0, take);
      if (take === chunk.length) box.items.shift();
      else box.items[0] = chunk.subarray(take);
      box.size -= take;
      box.credit -= take;
      const frame: StdioFrame = {kind: "stdio", channel, data: encode(slice)};
      if (this.#send) this.#send(frame); else this.#pending.push(frame);
    }
    if (!box.items.length && box.ended) {
      box.ended = false;
      const frame: StdioFrame = {kind: "stdio", channel, end: true};
      if (this.#send) this.#send(frame); else this.#pending.push(frame);
    }
    const waiting = box.waiting;
    if (waiting && box.size < MAX_QUEUED) { box.waiting = null; waiting(); }
  }

  /** Queue bytes for the parent; never drops data. Returns false when full. */
  sendChild(channel: StdioChannel, data: Uint8Array): boolean {
    const box = this.#outbox(channel);
    if (box.size + data.length > MAX_QUEUED) return false;
    box.items.push(data.slice());
    box.size += data.length;
    this.#pump(channel, box);
    return true;
  }

  onDrainChild(channel: StdioChannel, callback: () => void) {
    const box = this.#outbox(channel);
    if (box.size < MAX_QUEUED) { callback(); return; }
    box.waiting = callback;
  }

  endChild(channel: StdioChannel) {
    const box = this.#outbox(channel);
    box.ended = true;
    this.#pump(channel, box);
  }

  resumeChild(channel: StdioChannel) {
    if (channel === "stdin") this.#stdinWaiting = true;
    const queue = this.#queues.get(channel);
    if (!queue) return;
    queue.paused = false;
    this.#drain(channel, queue);
  }

  #drain(channel: StdioChannel, queue: Queue) {
    const sink = this.#sinks.get(channel);
    if (!sink || queue.paused) return;
    while (queue.items.length) {
      const chunk = queue.items[0]!;
      const ok = sink.pushChunk(chunk);
      queue.items.shift();
      queue.size -= chunk.length;
      const frame: StdioFrame = {kind: "stdio", channel, credit: chunk.length};
      if (this.#send) this.#send(frame); else this.#pending.push(frame);
      if (!ok) { queue.paused = true; return; }
    }
    if (queue.ended) sink.endStream();
  }

  interceptChild(frame: unknown): boolean {
    if (!isStdioFrame(frame)) return false;
    const channel = frame.channel;
    if (channel !== "stdin") {
      if (frame.credit !== undefined) {
        const box = this.#outbox(channel);
        box.credit += frame.credit;
        this.#pump(channel, box);
      }
      return true;
    }
    let queue = this.#queues.get(channel);
    if (!queue) { queue = {items: [], size: 0, ended: false, paused: false}; this.#queues.set(channel, queue); }
    if (frame.end) {
      queue.ended = true;
      this.#stdinEnded = true;
      this.#drain(channel, queue);
      return true;
    }
    if (frame.data !== undefined) {
      const bytes = decode(frame.data);
      if (queue.size + bytes.length > MAX_QUEUED) {
        queue.items.push(bytes);
        queue.size += bytes.length;
        queue.paused = true;
        return true;
      }
      queue.items.push(bytes);
      queue.size += bytes.length;
      this.#drain(channel, queue);
    }
    return true;
  }

  flushChild() {
    for (const [channel, queue] of this.#queues) {
      queue.ended = true;
      this.#drain(channel, queue);
    }
    for (const channel of ["stdout", "stderr"] as const) {
      const box = this.#outboxes.get(channel);
      if (box) { box.ended = true; this.#pump(channel, box); }
    }
  }
}

export const workerStdio = new ParentStdio();
export const childStdio = new ChildStdio();
