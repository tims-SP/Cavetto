// Spec: docs/specs/node-compat.md
// One table per Worker link. Tickets name only the other endpoint of a
// channel, never a descriptor or an address in a different worker's table.
import {checkTransfer} from "./clone-policy.ts";
import {DomError} from "./dom-exception.ts";
import {connectPort,endPort,enqueuePort,MessagePort,portInboxLimit,preparePort,queuedMessages} from "./message-port.ts";
import {encodeMessage,packWorkerStartup,prepareWorkerMessage,validateWorkerBuffers,workerTransfers,type WorkerTransfer} from "./thread-message.ts";
import {packWorkerData,unpackWorkerData,type Payload} from "./worker-data.ts";

export type PortOffer = {kind:"ports";ids:number[];data:Payload};
export type PortClosure = {kind:"closePorts";ids:number[]};
type Envelope = [number,unknown];
const capacity = 128;
function invalid():never {
  throw new DomError("Invalid, busy, or already transferred MessagePort","DataCloneError");
}

export class PortLinks {
  readonly #links = new Map<number,MessagePort>();
  #next = 1;
  #lastAccepted = 0;
  #closed = false;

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
        if (handles.length) invalid();
        const snapshot = prepareWorkerMessage(value);
        validateWorkerBuffers(buffers);
        // A value getter can close the sending port. Never detach a buffer
        // until the actual packet has been accepted for this live endpoint.
        if (this.#links.has(id) && !this.post([id,snapshot],buffers)) this.retire([id]);
      },
      receive:() => {
        if (!this.#links.has(id)) return;
        const packet = this.receive(id);
        if (packet === undefined) return;
        if (!Array.isArray(packet) || packet.length !== 2 || packet[0] !== id) invalid();
        return {message:packet[1]};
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

  prepare(value:unknown, handles:readonly unknown[], environment?:Map<unknown,unknown>) {
    if (!handles.some(item => item instanceof MessagePort)) return;
    const ports = handles.map(item => item instanceof MessagePort ? item : invalid());
    const moving = new Set(ports);
    if (moving.size !== ports.length) invalid();
    // Only a fresh Worker has a known empty inbox. Runtime offers cannot
    // assume how much space is left in the receiver's paused queues.
    let available = environment ? portInboxLimit : 0;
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
    const queues = environment && available < portInboxLimit ? plans.map(plan => plan.messages) : undefined;
    const {data,buffers,ids} = environment
      ? packWorkerStartup(value,environment,ports,queues) : packWorkerData(value,ports);
    // A getter can send another offer before this one. Assign tickets only
    // after graph traversal so the receiving FIFO sees increasing numbers.
    if (this.#next + ports.length > Number.MAX_SAFE_INTEGER) invalid();
    const frame:PortOffer = {kind:"ports",ids:plans.map(()=>this.side*this.#next++),data};
    const commit = () => {
      const finish = plans.map(({move,peer},index) => {
        const id = frame.ids[index]!;
        this.#links.set(id,peer);
        return move(this.#connection(id));
      });
      // Close notifications may run scheduling hooks. Commit the whole set first.
      for (const release of finish) release();
    };
    return {frame,data,buffers:buffers.slice(ports.length),ids,validate,commit};
  }

  send(value:unknown,handles:readonly unknown[],active?:()=>boolean) {
    const offer = this.prepare(value,handles);
    if (!offer) return false;
    // Startup has a separate binary packet. The later ticket envelope must
    // never turn binary data or key leases into JSON records.
    if (offer.buffers.length || offer.ids.length) invalid();
    const text = encodeMessage(offer.frame);
    offer.validate();
    if ((active && !active()) || !this.service(text)) invalid();
    offer.commit();
    return true;
  }

  accept(frame:PortOffer,buffers:unknown[]=[],keys:unknown[]=[]) {
    const {ids} = frame;
    if (this.#closed || !Array.isArray(ids) || !ids.length || ids.length > capacity) invalid();
    let received = 0;
    for (const id of this.#links.keys()) if (id*this.side < 0) received++;
    if (received + ids.length > capacity) invalid();
    // Retiring a port releases its slot, never its ticket. A single high
    // water mark rejects duplicate and stale offers without a tombstone set.
    let last = this.#lastAccepted;
    for (const id of ids) {
      if (!Number.isSafeInteger(id) || -id*this.side <= last) invalid();
      last = -id*this.side;
    }
    const ports = ids.map(id=>connectPort(this.#connection(id)));
    const message = unpackWorkerData(frame.data,[...ports,...buffers],keys);
    if (frame.data && typeof frame.data === "object" && "startup" in frame.data) {
      const {portQueues} = message as {portQueues?:unknown[][]};
      if (portQueues) {
        if (this.#links.size || !Array.isArray(portQueues) || portQueues.length !== ids.length) invalid();
        let remaining = portInboxLimit;
        for (const [index,queue] of portQueues.entries()) {
          if (!Array.isArray(queue) || queue.length > remaining) invalid();
          remaining -= queue.length;
          for (const value of queue) enqueuePort(ports[index]!,value,false);
        }
        // The startup snapshot may live for the entire lifetime of the realm.
        portQueues.length = 0;
      }
    }
    this.#lastAccepted = last;
    ids.forEach((id,index)=>this.#links.set(id,ports[index]!));
    return {message,ports};
  }

  deliver(packet:unknown) {
    if (!Array.isArray(packet) || packet.length !== 2 || !Number.isSafeInteger(packet[0])) invalid();
    const port = this.#links.get(packet[0]);
    if (!port) return;
    enqueuePort(port,packet[1],this.#available() <= 0);
  }

  discard(ids:number[]) {
    this.service(encodeMessage({kind:"closePorts",ids}));
    this.retire(ids);
  }
  retire(ids:number[]) {
    for (const id of ids) {
      const port = this.#links.get(id);
      if (port) {
        this.#links.delete(id);
        endPort(port);
      }
    }
  }
  disconnect() {
    this.#closed = true;
    this.retire([...this.#links.keys()]);
  }
}
