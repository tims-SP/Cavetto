// Spec: docs/specs/node-compat.md
import {Readable, Writable} from "node:stream";

type Channel = "stdin" | "stdout" | "stderr";
export type StdioFrame = {kind: "stdio"; channel: Channel} & (
  | {data: string}
  | {ack: true}
  | {closed: true}
  | {end: true}
);
type Send = (frame: StdioFrame) => boolean;
type Complete = (error?: Error | null) => void;

// A 24 KiB slice fits in the 64 KiB service envelope after base64 encoding.
// Writable serializes writes. Each channel sends just one frame at a time,
// so even one-byte writes cannot flood the host's bounded service inbox.
const frameBytes = 24 * 1024;

export class StdioWriter extends Writable {
  readonly #channel: Channel;
  readonly #send: Send;
  #active?: {data: Buffer; offset: number; complete: Complete} | undefined;
  #closed = false;

  constructor(channel: Channel, send: Send) {
    super({highWaterMark: 65536});
    this.#channel = channel;
    this.#send = send;
  }

  override _write(data: Buffer, _encoding: BufferEncoding, complete: Complete) {
    this.#active = {data, offset: 0, complete};
    this.#advance();
  }

  #finish(error?: Error) {
    const current = this.#active;
    this.#active = undefined;
    current?.complete(error);
  }

  #advance() {
    const current = this.#active;
    if (!current) return;
    if (this.#closed) return this.#finish(closedPipe());
    if (current.offset === current.data.length) return this.#finish();
    const end = Math.min(current.offset + frameBytes, current.data.length);
    const data = current.data.toString("base64", current.offset, end);
    try {
      if (!this.#send({kind: "stdio", channel: this.#channel, data})) throw closedPipe();
      current.offset = end;
    } catch (error) {
      this.#finish(error as Error);
    }
  }

  acknowledge() {
    this.#advance();
  }

  #end() {
    if (this.#closed) return;
    this.#closed = true;
    if (!this.#send({kind: "stdio", channel: this.#channel, end: true})) throw closedPipe();
  }

  override _final(complete: Complete) {
    try { this.#end(); }
    catch (error) { return complete(error as Error); }
    complete();
  }

  override _destroy(error:Error|null,done:(error:Error|null)=>void) {
    // An explicit writer.destroy() skips _final. End the reader even if it
    // is waiting for its first chunk. A peer disconnect must not echo EOF.
    try { this.#end(); }
    catch (failure) { error ??= failure as Error; }
    this.#finish(error ?? closedPipe());
    done(error);
  }

  disconnect() {
    this.#closed = true;
    this.destroy();
  }
}

function closedPipe() {
  return Object.assign(new Error("Worker stream closed"), {code: "EPIPE"});
}

export class StdioReader extends Readable {
  readonly #channel: Channel;
  readonly #send: Send;
  #paused = false;
  #ended = false;
  #reading = false;

  constructor(channel: Channel, send: Send) {
    super({highWaterMark: 65536});
    this.#channel = channel;
    this.#send = send;
  }

  get waiting() {
    return this.#reading && !this.#ended && !this.destroyed;
  }

  override _read() {
    this.#reading = true;
    if (this.#paused) this.#ack();
  }

  #ack() {
    this.#paused = false;
    if (!this.#ended) this.#send({kind: "stdio", channel: this.#channel, ack: true});
  }

  receive(frame: StdioFrame) {
    if ("end" in frame) return this.finish();
    if ("data" in frame && !this.#ended) {
      if (this.push(Buffer.from(frame.data, "base64"))) this.#ack();
      else if (!this.#ended) this.#paused = true;
    }
  }

  override _destroy(error:Error|null,done:(error:Error|null)=>void) {
    // A paused reader has deliberately withheld its ACK. Closing it must
    // release the writer instead of leaving that Worker alive indefinitely.
    if (!this.#ended) {
      this.#ended = true;
      this.#paused = false;
      try { this.#send({kind:"stdio",channel:this.#channel,closed:true}); }
      catch (failure) { error ??= failure as Error; }
    }
    done(error);
  }

  finish() {
    if (this.#ended) return;
    this.#ended = true;
    this.#paused = false;
    this.push(null);
  }
}
