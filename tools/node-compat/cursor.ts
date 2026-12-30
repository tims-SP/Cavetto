// Spec: docs/specs/node-compat.md
import {isWritable} from "node:stream";
import {received} from "./argument-errors.ts";
type Stream = NodeJS.WritableStream;
type Callback = (error?: Error | null) => void;
const csi = "\x1b[";
const column = (x: number, y?: number) => csi + (typeof y === "number" ? `${y+1};${x+1}H` : `${x+1}G`);
const motion = (x: number, y: number) =>
  (x < 0 ? csi + (-x) + "D" : x > 0 ? csi + x + "C" : "") +
  (y < 0 ? csi + (-y) + "A" : y > 0 ? csi + y + "B" : "");
const erase = (dir: number) => csi + (dir < 0 ? "1K" : dir > 0 ? "0K" : "2K");

function coded(ErrorClass: new (message?: string) => Error, name: string, code: string, message: string) {
  const error = Object.assign(new ErrorClass(message), {code});
  Object.defineProperty(error, "toString", {
    value: () => `${name} [${code}]: ${message}`,
    enumerable: false,
    writable: true,
    configurable: true,
  });
  return error;
}
function invalid(name: string, expected: string, value: unknown) {
  return coded(TypeError, "TypeError", "ERR_INVALID_ARG_TYPE",
    `The "${name}" ${name.includes(".") ? "property" : "argument"} must be ${expected}. Received ${received(value)}`);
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
    throw coded(TypeError, "TypeError", "ERR_INVALID_ARG_VALUE", `The argument 'x' is invalid. Received NaN`);
  }
  if (typeof y === "number" && Number.isNaN(y)) {
    throw coded(TypeError, "TypeError", "ERR_INVALID_ARG_VALUE", `The argument 'y' is invalid. Received NaN`);
  }
  if (typeof x !== "number" && typeof y === "number" && stream != null) {
    throw coded(TypeError, "TypeError", "ERR_INVALID_CURSOR_POS", "Cannot set cursor row without setting its column");
  }
  return write(stream, typeof x === "number" ? column(x,y) : "",cb);
}
export function moveCursor(stream: Stream | null, x: number, y: number, cb?: Callback) {
  if (cb !== undefined && typeof cb !== "function") throw invalid("callback", "of type function", cb);
  if (stream == null || !(x || y)) {
    if (cb) process.nextTick(cb, null);
    return true;
  }
  return stream.write(motion(x,y), cb);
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
    throw coded(RangeError, "RangeError", "ERR_OUT_OF_RANGE",
      `The value of "${name}" is out of range. It must be ${expected}. Received ${value}`);
  }
}

export class Readline {
  readonly #stream: Stream;
  readonly #auto: boolean;
  #pending: string[] = [];
  constructor(stream: Stream, options: {autoCommit?: boolean} = {}) {
    if (!isWritable(stream)) throw invalid("stream","an instance of Writable",stream);
    if (options?.autoCommit != null) {
      if (typeof options.autoCommit !== "boolean") {
        throw invalid("options.autoCommit","of type boolean",options.autoCommit);
      }
      this.#auto = options.autoCommit;
    } else {
      this.#auto = false;
    }
    this.#stream = stream;
  }
  #push(data: string) {
    if (data) {
      if (this.#auto) process.nextTick(() => this.#stream.write(data));
      else this.#pending.push(data);
    }
    return this;
  }
  cursorTo(x: number,y?: number) {
    integer("x",x);
    if (y != null) integer("y",y);
    return this.#push(column(x,y ?? undefined));
  }
  moveCursor(dx: number,dy: number) {
    if (dx || dy) {
      integer("dx",dx);
      integer("dy",dy);
      return this.#push(motion(dx,dy));
    }
    return this;
  }
  clearLine(dir: number) { integer("dir",dir,-1,1); return this.#push(erase(dir)); }
  clearScreenDown() { return this.#push(csi+"0J"); }
  rollback() { this.#pending = []; return this; }
  commit() {
    return new Promise<Error | null | undefined>((resolve) => {
      this.#stream.write(this.#pending.join(""),resolve);
      this.#pending = [];
    });
  }
}
