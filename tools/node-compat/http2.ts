// Spec: docs/specs/node-compat.md
// Hyper owns framing, flow control and connection state. Delivery to JS is bounded.
export {sensitiveHeaders, getDefaultSettings, getPackedSettings, getUnpackedSettings} from "./http2-settings.ts";
import {EventEmitter} from "node:events";
import {Buffer} from "node:buffer";
import {Duplex} from "node:stream";
import {nextId, rpc, sockets} from "./bridge.cjs";
import {Server} from "node:http";
import {isIP} from "./net.cjs";
import {promises as dns} from "./dns.cjs";

type Headers = Record<string, string | number>;
type Result = {error?: string; headers: Headers; body: string};
type Options = {rejectUnauthorized?: boolean; servername?: string; key?: unknown; cert?: unknown};
export const constants = Object.freeze({
  HTTP2_HEADER_PATH: ":path", HTTP2_HEADER_METHOD: ":method", HTTP2_HEADER_SCHEME: ":scheme",
  HTTP2_HEADER_AUTHORITY: ":authority", HTTP2_HEADER_STATUS: ":status", HTTP2_METHOD_GET: "GET",
  HTTP2_METHOD_POST: "POST", HTTP_STATUS_OK: 200, NGHTTP2_NO_ERROR: 0, NGHTTP2_CANCEL: 8,
});

function failure(code: string) { return Object.assign(new Error(code), {code}); }

class ClientStream extends Duplex {
  readonly id = nextId();
  #chunks: Buffer[] = [];
  #size = 0;
  constructor(readonly session: ClientSession, readonly headers: Headers) { super(); }
  override _read() { /* The host delivers a single bounded response per stream. */ }
  override _write(chunk: Buffer, _encoding: string, done: (error?: Error) => void) {
    this.#size += chunk.length;
    if (this.#size > 256 * 1024) return done(failure("ERR_HTTP2_OUT_OF_STREAMS"));
    this.#chunks.push(Buffer.from(chunk));
    done();
  }
  override _final(done: (error?: Error) => void) {
    const body = Buffer.concat(this.#chunks).toString("base64");
    this.#chunks = [];
    this.session.submit(this, body);
    done();
  }
  deliver(result: Result) {
    if (this.destroyed) return;
    if (result.error) { this.destroy(new Error(result.error)); return; }
    this.emit("response", result.headers);
    if (result.body) this.push(Buffer.from(result.body, "base64"));
    this.push(null);
  }
}

class ClientSession extends EventEmitter {
  #id: number | undefined;
  #pending = new Map<number, ClientStream>();
  #queue = new Map<ClientStream, string>();
  closed = false;
  destroyed = false;
  connecting = true;
  constructor(readonly origin: URL, options: Options) {
    super();
    if (options.rejectUnauthorized === false) throw failure("EACCES");
    void this.#open(options).catch(error => this.destroy(error));
  }
  async #open(options: Options) {
    const tls = this.origin.protocol === "https:";
    const host = this.origin.hostname.replace(/^\[|\]$/g, "");
    const ip = isIP(host) ? host : (await dns.lookup(host)).address;
    if (this.destroyed) return;
    this.#id = rpc("connect", ip, Number(this.origin.port || (tls ? 443 : 80)),
      tls ? options.servername || host : null, tls, true);
    sockets.set(this.#id, this);
  }
  hostConnected() {
    this.connecting = false;
    for (const [stream, body] of this.#queue) this.submit(stream, body);
    this.#queue.clear();
    this.emit("connect", this);
  }
  hostResponse([id, result]: [number, Result]) {
    const stream = this.#pending.get(id);
    this.#pending.delete(id);
    stream?.deliver(result);
    this.#finish();
  }
  hostClosed(reason: string) {
    this.#id = undefined;
    this.destroy(reason && !this.closed ? new Error(reason) : undefined);
  }
  request(headers: Headers = {}, options: {endStream?: boolean} = {}) {
    if (this.closed || this.destroyed) throw failure("ERR_HTTP2_INVALID_SESSION");
    if (this.#pending.size >= 16) throw failure("ERR_HTTP2_OUT_OF_STREAMS");
    const stream = new ClientStream(this, {...headers});
    this.#pending.set(stream.id, stream);
    stream.once("close", () => {
      this.#pending.delete(stream.id);
      this.#queue.delete(stream);
      this.#finish();
    });
    if (options.endStream ?? ["GET", "HEAD", "DELETE"].includes(String(headers[":method"] || "GET"))) {
      stream.end();
    }
    return stream;
  }
  submit(stream: ClientStream, body: string) {
    if (this.connecting) { this.#queue.set(stream, body); return; }
    const {headers, id} = stream;
    const path = String(headers[":path"] ?? "/");
    const fields = Object.create(null);
    for (const [name, value] of Object.entries(headers)) {
      if (!name.startsWith(":")) fields[name] = String(value);
    }
    try {
      if (!path.startsWith("/") || (headers[":authority"] && headers[":authority"] !== this.origin.host)) {
        throw failure("ERR_HTTP2_INVALID_PSEUDOHEADER");
      }
      rpc("h2_request", this.#id, {
        id, url: this.origin.origin + path, method: headers[":method"] ?? "GET", headers: fields, body,
      });
    } catch (error) {
      stream.destroy(error instanceof Error ? error : new Error(String(error)));
    }
  }
  close(callback?: () => void) {
    if (callback) this.once("close", callback);
    this.closed = true;
    this.#finish();
  }
  #finish() {
    if (this.closed && !this.#pending.size) this.destroy();
  }
  destroy(error?: Error) {
    if (this.destroyed) return;
    this.destroyed = true;
    this.closed = true;
    if (this.#id !== undefined) {
      sockets.delete(this.#id);
      rpc("command", this.#id, "close");
    }
    for (const stream of this.#pending.values()) stream.destroy(error ?? failure("ERR_HTTP2_STREAM_CANCEL"));
    this.#pending.clear();
    this.#queue.clear();
    if (error) this.emit("error", error);
    this.emit("close");
  }
}
export function connect(authority: URL | string, options: Options | (() => void) = {}, listener?: () => void) {
  const origin = new URL(authority);
  if (!["http:", "https:"].includes(origin.protocol)) throw failure("ERR_HTTP2_UNSUPPORTED_PROTOCOL");
  if (typeof options === "function") { listener = options; options = {}; }
  const session = new ClientSession(origin, options);
  if (listener) session.once("connect", listener);
  return session;
}

type Handler = (req: import("http").IncomingMessage, res: import("http").ServerResponse) => void;
function server(tls: boolean, options: Options | Handler = {}, listener?: Handler) {
  if (typeof options === "function") { listener = options; options = {}; }
  if (options.key || options.cert) throw failure("EACCES");
  return Object.assign(new Server({}, listener), {_tls: tls, _http2: true});
}
export function createServer(options?: Options | Handler, listener?: Handler) {
  return server(false, options, listener);
}
export function createSecureServer(options?: Options | Handler, listener?: Handler) {
  return server(true, options, listener);
}
