// Spec: docs/specs/node-compat.md
// One table per Worker link. Tickets name only the other endpoint of a
// channel, never a descriptor or an address in a different worker's table.
import {checkTransfer} from "./clone-policy.ts";
import {DomError} from "./dom-exception.ts";
import {
  connectPort,discardPort,endPort,enqueuePort,MessagePort,portInboxLimit,preparePort,queuedMessages,type PortDelivery,
} from "./message-port.ts";
import {
  encodeMessage,packPortMessage,packWorkerStartup,prepareWorkerMessage,
  validateWorkerBuffers,workerTransfers,type WorkerTransfer,
} from "./thread-message.ts";
import {restoreWorkerGraph,unpackWorkerData,type Payload,type WorkerGraph} from "./worker-data.ts";

export type PortOffer = {kind:"ports";ids:number[];data:Payload};
export type PortClosure = {kind:"closePorts";ids:number[]};
// The envelope keeps the first fresh ticket for asynchronous delivery.
// Parent-to-child offers have a separate native FIFO route so parentPort
// can take one synchronously without exposing an envelope as ordinary data.
// This exact integer is accepted by port_id but never issued to an endpoint.
const offerRoute = Number.MAX_SAFE_INTEGER;
// A port-to-port transfer prepends its existing route to the offer. User
// data always remains the second item of an ordinary two-item envelope.
type Envelope = [number,unknown] | [number,number[],WorkerGraph] | [number,number,number[],WorkerGraph];
export function parentRoute(packet:Envelope) {
  return packet.length === 3 ? offerRoute : packet[0];
}
const capacity = 128;
const schedule = globalThis.setTimeout, cancel = globalThis.clearTimeout;
const retryLimit = 10;
function invalid():never {
  throw new DomError("Invalid, busy, or already transferred MessagePort","DataCloneError");
}

export class PortLinks {
  readonly #links = new Map<number,MessagePort>();
  #next = 1;
  #lastAccepted = 0;
  #closed = false;
  readonly #releases = new Set<number>();
  #retry:ReturnType<typeof setTimeout>|undefined;
  #scheduling = false;
  #attempts = 0;

  constructor(
    private readonly side:1|-1,
    private readonly service:(text:string)=>boolean,
    private readonly post:(packet:Envelope,buffers:ArrayBuffer[])=>boolean,
    private readonly receive:(id:number)=>unknown,
  ) {}

  #connection(id:number) {
    return {
      postMessage:(value:unknown,transfer:WorkerTransfer) => {
        const {buffers,handles} = workerTransfers(transfer);
        if (handles.length) {
          if (!this.send(value,handles,buffers,id)) invalid();
          return;
        }
        const snapshot = prepareWorkerMessage(value);
        validateWorkerBuffers(buffers);
        // A value getter can close the sending port. Never detach a buffer
        // until the actual packet has been accepted for this live endpoint.
        if (this.#links.has(id) && !this.post([id,snapshot],buffers)) this.retire([id]);
      },
      receive:() => {
        if (!this.#links.has(id)) return;
        const packet = this.receive(id);
        if (packet !== undefined) return this.#entry(id,packet);
      },
      close:() => {
        if (!this.#links.has(id)) return;
        this.service(encodeMessage({kind:"closePorts",ids:[id]}));
        this.#links.delete(id);
      },
    };
  }

  // Paused queues on all endpoints share the native link's inbox budget.
  #available() {
    let remaining = this.side === 1 ? capacity : portInboxLimit;
    for (const endpoint of this.#links.values()) {
      remaining -= queuedMessages(endpoint);
      if (remaining <= 0) break;
    }
    return remaining;
  }

  #plan(handles:readonly unknown[],available:number) {
    if (!handles.some(item => item instanceof MessagePort)) return;
    const ports = handles.map(item => item instanceof MessagePort ? item : invalid());
    const moving = new Set(ports);
    if (moving.size !== ports.length) invalid();
    const plans = ports.map(port => {
      const plan = preparePort(port,available);
      if (!plan || moving.has(plan.peer)) invalid();
      available -= plan.messages.length;
      return plan;
    });
    const validate = () => {
      checkTransfer(ports);
      let used = 0;
      for (const id of this.#links.keys()) if (id*this.side > 0) used++;
      if (this.#closed || used + ports.length > capacity) invalid();
      // The retained half may also have unread local messages. It becomes
      // part of this link at commit and must fit alongside existing queues.
      let remaining = this.#available();
      for (const plan of plans) {
        const queued = queuedMessages(plan.peer);
        if (!plan.valid() || queued > portInboxLimit || queued > remaining) invalid();
        remaining -= queued;
      }
    };
    validate();
    const queues = plans.some(plan => plan.messages.length) ? plans.map(plan => plan.messages) : undefined;
    // A getter can send another offer before this one. Assign tickets only
    // after graph traversal so the receiving FIFO sees increasing numbers.
    const issue = () => {
      validate();
      if (this.#next + ports.length > offerRoute) invalid();
      const ids = plans.map(()=>this.side*this.#next++);
      const commit = () => {
        const finish = plans.map(({move,peer},index) => {
          const id = ids[index]!;
          this.#links.set(id,peer);
          return move(this.#connection(id));
        });
        // Close notifications may run scheduling hooks. Commit the whole set first.
        for (const release of finish) release();
      };
      return {ids,commit};
    };
    return {ports,queues,validate,issue};
  }

  prepare(value:unknown, handles:readonly unknown[], environment:Map<unknown,unknown>) {
    const plan = this.#plan(handles,portInboxLimit);
    if (!plan) return;
    const {data,buffers,ids} = packWorkerStartup(value,environment,plan.ports,plan.queues);
    const tickets = plan.issue();
    const frame:PortOffer = {kind:"ports",ids:tickets.ids,data};
    return {frame,data,buffers:buffers.slice(plan.ports.length),ids,validate:plan.validate,commit:tickets.commit};
  }

  send(value:unknown,handles:readonly unknown[],buffers:ArrayBuffer[],recipient?:number|(()=>boolean)) {
    // Only a fresh Worker has a known empty inbox. Runtime offers cannot
    // assume how much space is left in the receiver's paused queues.
    const plan = this.#plan(handles,0);
    if (!plan) return false;
    const graph = packPortMessage(value,plan.ports);
    validateWorkerBuffers(buffers);
    const {ids,commit} = plan.issue();
    // A getter in the graph may close this endpoint. Check the live route
    // again before admission can detach any of the caller's buffers.
    const open = typeof recipient === "number" ? this.#links.has(recipient) : !recipient || recipient();
    const packet:Envelope = typeof recipient === "number" ? [recipient,ids[0]!,ids,graph] : [ids[0]!,ids,graph];
    if (!open || !this.post(packet,buffers)) invalid();
    commit();
    return true;
  }

  #bind(ids:number[],decode:(ports:MessagePort[],used:Set<unknown>)=>unknown):PortDelivery {
    if (this.#closed || !Array.isArray(ids) || !ids.length || ids.length > capacity) invalid();
    // Releases still in flight occupy the sender's slots until admitted.
    let received = this.#releases.size;
    for (const id of this.#links.keys()) if (id*this.side < 0 && !this.#releases.has(id)) received++;
    if (received + ids.length > capacity) invalid();
    // Retiring a port releases its slot, never its ticket. A single high
    // water mark rejects duplicate and stale offers without a tombstone set.
    let last = this.#lastAccepted;
    for (const id of ids) {
      if (!Number.isSafeInteger(id) || -id*this.side <= last || -id*this.side >= offerRoute) invalid();
      last = -id*this.side;
    }
    const ports = ids.map(id=>connectPort(this.#connection(id)));
    // A value-only receive has no event.ports array. Record exactly which
    // markers the decoder encounters, including aliases in Maps and Sets.
    const used = new Set<unknown>();
    const message = decode(ports,used);
    this.#lastAccepted = last;
    ids.forEach((id,index)=>this.#links.set(id,ports[index]!));
    const releaseUnused = () => {
      const unused:MessagePort[] = [];
      const tickets:number[] = [];
      ports.forEach((port,index) => {
        if (used.has(port)) return;
        unused.push(port);
        tickets.push(ids[index]!);
      });
      if (tickets.length) this.discard(tickets,unused);
    };
    return {message,ports,releaseUnused,discard:()=>this.discard(ids,ports)};
  }

  // Startup data and older JSON service frames keep their original decoder.
  accept(frame:PortOffer,buffers:unknown[]=[],keys:unknown[]=[]) {
    return this.#bind(frame.ids,(ports,used) => this.#unpack(frame,ports,buffers,keys,used));
  }

  #unpack(frame:PortOffer,ports:MessagePort[],buffers:unknown[],keys:unknown[],used:Set<unknown>) {
    const message = unpackWorkerData(frame.data,[...ports,...buffers],keys,used);
    if (frame.data && typeof frame.data === "object" && "startup" in frame.data) {
      const {portQueues} = message as {portQueues?:unknown[][]};
      if (portQueues) {
        if (this.#links.size || !Array.isArray(portQueues) || portQueues.length !== ports.length) invalid();
        let remaining = portInboxLimit;
        for (const [index,queue] of portQueues.entries()) {
          if (!Array.isArray(queue) || queue.length > remaining) invalid();
          remaining -= queue.length;
          for (const value of queue) enqueuePort(ports[index]!,{message:value},false);
        }
        // The startup snapshot may live for the entire lifetime of the realm.
        portQueues.length = 0;
      }
    }
    return message;
  }

  #offer(packet:unknown,target?:number) {
    const start = target === undefined ? 0 : 1;
    if (!Array.isArray(packet) || packet.length !== start + 3) invalid();
    const ids = packet[start+1];
    if (!Array.isArray(ids) || ids[0] !== packet[start] || (target !== undefined && ids.includes(target))) invalid();
    return this.#bind(ids,(ports,used) => restoreWorkerGraph(packet[start+2],ports,used));
  }

  #entry(id:number,packet:unknown) {
    if (!Array.isArray(packet) || packet[0] !== id || id === 0 || Math.abs(id) >= offerRoute) invalid();
    if (packet.length === 2) return {message:packet[1]};
    return this.#offer(packet,id);
  }

  receiveOffer() {
    if (this.side !== -1 || this.#closed) return;
    const packet = this.receive(offerRoute);
    if (packet !== undefined) return this.#offer(packet);
  }

  deliver(packet:unknown) {
    if (!Array.isArray(packet) || !Number.isSafeInteger(packet[0])) invalid();
    if (packet.length === 3) return this.#offer(packet);
    // Look up the destination before binding any newly received ports.
    // A closed destination still owes the sender a release for the offer.
    const port = this.#links.get(packet[0]);
    const entry = this.#entry(packet[0],packet);
    enqueuePort(port,entry,this.#available() <= 0);
  }

  // A saturated link may have no free slots to offer more ports. Once
  // timers stop, ordinary incoming traffic can still return those slots.
  drainReleases() {
    if (this.#attempts === retryLimit) this.#flushReleases();
  }

  // A listener can fill the outbox before we discover that it saw only
  // the value. Keep at most one link's worth of undelivered tickets. One
  // unreferenced wake retries the batch, with no slot reserved for cleanup.
  #flushReleases() {
    if (!this.#releases.size || this.#closed || this.#retry || this.#scheduling) return;
    const ids = [...this.#releases];
    try {
      // A false return means the peer has already gone away.
      this.service(encodeMessage({kind:"closePorts",ids}));
    } catch (error) {
      if ((error as {code?:string})?.code !== "ENOBUFS" || typeof schedule !== "function") throw error;
      // After the bounded backoff only fresh traffic can trigger a retry.
      if (this.#attempts >= retryLimit) return;
      this.#scheduling = true;
      try {
        const timer = schedule(() => {
          if (this.#retry !== timer) return;
          this.#retry = undefined;
          this.#flushReleases();
        }, 1 << this.#attempts++);
        timer.unref();
        // An async init hook may have disconnected this generation.
        if (this.#closed || !this.#releases.size) cancel(timer);
        else this.#retry = timer;
      } catch (failure) {
        // Timer admission has its own budget. Wait for the next ordinary
        // turn instead of masking a listener failure with a cleanup error.
        if ((failure as {code?:string})?.code !== "ENOBUFS") throw failure;
        this.#attempts = retryLimit;
      } finally { this.#scheduling = false; }
      return;
    }
    this.#releases.clear();
    this.#attempts = 0;
  }

  #cancelRetry() {
    const timer = this.#retry;
    this.#retry = undefined;
    this.#attempts = 0;
    if (timer) cancel(timer);
  }

  discard(ids:number[],ports?:MessagePort[]) {
    try {
      if (!this.#closed) {
        for (const id of ids) {
          if (ports && !this.#links.has(id)) continue;
          if (this.#releases.size >= capacity && !this.#releases.has(id)) invalid();
          this.#releases.add(id);
        }
        this.#flushReleases();
      }
    } finally {
      // The peer may already have retired an undelivered endpoint. Its
      // paused entries still belong to this offer until it is discarded.
      ids.forEach((id,index) => {
        const port = this.#links.get(id) ?? ports?.[index];
        this.#links.delete(id);
        if (port) discardPort(port);
      });
    }
  }
  retire(ids:number[]) {
    for (const id of ids) {
      this.#releases.delete(id);
      const port = this.#links.get(id);
      if (port) {
        this.#links.delete(id);
        endPort(port);
      }
    }
    if (!this.#releases.size) this.#cancelRetry();
  }
  disconnect() {
    this.#closed = true;
    this.#releases.clear();
    this.retire([...this.#links.keys()]);
  }
}
