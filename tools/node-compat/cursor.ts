// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
type Stream = NodeJS.WritableStream;
type Callback = (error?: Error | null) => void;
const csi = "\x1b[";
const column = (x: number, y?: number) => csi + (typeof y === "number" ? `${y+1};${x+1}H` : `${x+1}G`);
const motion = (x: number, y: number) =>
  (x ? csi + Math.abs(x) + (x < 0 ? "D" : "C") : "") +
  (y ? csi + Math.abs(y) + (y < 0 ? "A" : "B") : "");
const erase = (dir: number) => csi + (dir < 0 ? "1K" : dir > 0 ? "0K" : "2K");

function invalid(name: string, expected: string, value: unknown) {
  return Object.assign(new TypeError(`The "${name}" argument must be ${expected}. Received ${received(value)}`),
    {code: "ERR_INVALID_ARG_TYPE"});
}
function write(stream: Stream | null, data: string, cb?: Callback) {
  if (cb !== undefined && typeof cb !== "function") throw invalid("callback", "of type function", cb);
  if (stream == null || !data) {
    if (cb) process.nextTick(cb, null);
    return true;
  }
  return stream.write(data, cb);
}
export function cursorTo(stream: Stream | null, x: number, y?: number | Callback, cb?: Callback) {
  if (cb !== undefined && typeof cb !== "function") throw invalid("callback", "of type function", cb);
  if (typeof y === "function") { cb = y; y = undefined; }
  if (typeof x === "number" && Number.isNaN(x)) {
    throw Object.assign(new TypeError(`The argument 'x' is invalid. Received NaN`), {code:"ERR_INVALID_ARG_VALUE"});
  }
  if (typeof y === "number" && Number.isNaN(y)) {
    throw Object.assign(new TypeError(`The argument 'y' is invalid. Received NaN`), {code:"ERR_INVALID_ARG_VALUE"});
  }
  if (typeof x !== "number" && typeof y === "number" && stream != null) {
    throw Object.assign(new TypeError("Cannot set cursor row without setting its column"), {code:"ERR_INVALID_CURSOR_POS"});
  }
  return write(stream, typeof x === "number" ? column(x,y) : "",cb);
}
export function moveCursor(stream: Stream | null, x: number, y: number, cb?: Callback) {
  return write(stream, motion(x,y), cb);
}
export function clearLine(stream: Stream | null, dir: number, cb?: Callback) {
  return write(stream, erase(dir), cb);
}
export function clearScreenDown(stream: Stream | null, cb?: Callback) {
  return write(stream,csi+"0J",cb);
}

function integer(name: string, value: number, min = Number.MIN_SAFE_INTEGER, max = Number.MAX_SAFE_INTEGER) {
  if (typeof value !== "number") throw invalid(name,"of type number",value);
  if (!Number.isSafeInteger(value) || value < min || value > max) {
    const expected = Number.isInteger(value) ? `>= ${min} && <= ${max}` : "an integer";
    throw Object.assign(new RangeError(`The value of "${name}" is out of range. It must be ${expected}. Received ${value}`),
      {code: "ERR_OUT_OF_RANGE"});
  }
}

export class Readline {
  readonly #stream: Stream;
  readonly #auto: boolean;
  #pending: string[] = [];
  constructor(stream: Stream, options: {autoCommit?: boolean} = {}) {
    if (!stream || typeof stream.write !== "function") throw invalid("stream","an instance of Writable",stream);
    if (options?.autoCommit !== undefined && typeof options.autoCommit !== "boolean") {
      throw invalid("options.autoCommit","of type boolean",options.autoCommit);
    }
    this.#stream = stream;
    this.#auto = options?.autoCommit ?? false;
  }
  #push(data: string) {
    if (data && this.#auto) process.nextTick(() => this.#stream.write(data));
    else if (data) this.#pending.push(data);
    return this;
  }
  cursorTo(x: number,y?: number) {
    integer("x",x);
    if (y !== undefined) integer("y",y);
    return this.#push(column(x,y));
  }
  moveCursor(dx: number,dy: number) {
    integer("dx",dx);
    integer("dy",dy);
    return this.#push(motion(dx,dy));
  }
  clearLine(dir: number) { integer("dir",dir,-1,1); return this.#push(erase(dir)); }
  clearScreenDown() { return this.#push(csi+"0J"); }
  rollback() { this.#pending = []; return this; }
  commit() {
    const data = this.#pending.join("");
    this.#pending = [];
    return new Promise<void>((resolve,reject) => {
      this.#stream.write(data,error => error ? reject(error) : resolve());
    });
  }
}
