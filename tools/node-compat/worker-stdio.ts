// Spec: docs/specs/node-compat.md
import {Readable, Writable} from "node:stream";

type Channel = "stdin" | "stdout" | "stderr";
export type StdioFrame = {kind: "stdio"; channel: Channel} & (
  | {data: string}
  | {ack: true}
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

  override _final(complete: Complete) {
    try {
      if (!this.#closed && !this.#send({kind: "stdio", channel: this.#channel, end: true})) {
        throw closedPipe();
      }
    } catch (error) {
      complete(error as Error);
      return;
    }
    complete();
  }

  disconnect() {
    this.#closed = true;
    this.destroy();
    this.#finish(closedPipe());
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
      else this.#paused = true;
    }
  }

  finish() {
    if (this.#ended) return;
    this.#ended = true;
    this.push(null);
  }
}
