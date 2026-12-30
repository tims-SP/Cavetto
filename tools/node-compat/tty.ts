// Spec: docs/specs/node-compat.md
// Cavetto uses virtual descriptors. Only native stdio may enable real fd2.
import * as cursor from "./cursor.ts";
import {Writable} from "node:stream";
import {forcedColorDepth, terminalOutput, type TerminalOutput} from "./tty-output.ts";
export function isatty(fd: unknown): boolean {
  return fd === 2 && terminalOutput !== undefined;
}

function rejectDescriptor(fd: number): never {
  if (!Number.isInteger(fd) || fd < 0 || fd > 0x7fffffff) {
    throw Object.assign(new RangeError("Invalid file descriptor"), {code: "ERR_INVALID_FD"});
  }
  throw Object.assign(new Error("No terminal attached"), {code: "ERR_TTY_INIT_FAILED"});
}
type Env = Record<string,string|undefined>;
type Callback = (error?: Error | null) => void;
const ciDepths = [
  ["APPVEYOR", 8], ["BUILDKITE", 8], ["CIRCLECI", 24], ["DRONE", 8],
  ["GITEA_ACTIONS", 24], ["GITHUB_ACTIONS", 24], ["GITLAB_CI", 8], ["TRAVIS", 8],
] as const;
let warnedColorConflict = false;
function colorDepth(env:Env) {
  const forced = env.FORCE_COLOR !== undefined ? (forcedColorDepth(env.FORCE_COLOR) ?? 1) : undefined;
  if (forced !== undefined) {
    if (forced > 1 && !warnedColorConflict) {
      const disabled = ["NODE_DISABLE_COLORS", "NO_COLOR"].filter(key => env[key] !== undefined && env[key] !== "");
      if (disabled.length) {
        process.emitWarning(`The '${disabled.join("' and '")}' env is ignored due to the 'FORCE_COLOR' env being set.`, "Warning");
        warnedColorConflict = true;
      }
    }
    return forced;
  }
  if ((env.NODE_DISABLE_COLORS !== undefined && env.NODE_DISABLE_COLORS !== "") ||
      (env.NO_COLOR !== undefined && env.NO_COLOR !== "")) return 1;
  if (env.TERM === "dumb") return 1;
  if (env.TMUX) return 24;
  if (Object.hasOwn(env, "TF_BUILD") && Object.hasOwn(env, "AGENT_NAME")) return 4;
  if (Object.hasOwn(env, "CI")) {
    for (const [name, depth] of ciDepths) {
      if (Object.hasOwn(env, name)) return depth;
    }
    return env.CI_NAME === "codeship" ? 8 : 1;
  }
  if ("TEAMCITY_VERSION" in env) {
    return /^(?:9\.0*[1-9]\d*|\d{2,})\./.test(env.TEAMCITY_VERSION ?? "") ? 4 : 1;
  }
  switch (env.TERM_PROGRAM) {
    case "iTerm.app":
      return !env.TERM_PROGRAM_VERSION || /^[0-2]\./.test(env.TERM_PROGRAM_VERSION) ? 8 : 24;
    case "HyperTerm":
    case "MacTerm":
      return 24;
    case "Apple_Terminal":
      return 8;
  }
  if (env.COLORTERM === "truecolor" || env.COLORTERM === "24bit") return 24;
  if (env.TERM) {
    if (/truecolor/.test(env.TERM)) return 24;
    if (/^xterm-256/.test(env.TERM)) return 8;
    const name = String.prototype.toLowerCase.call(env.TERM);
    if (/^(?:mosh|rxvt-unicode-24bit|terminator|xterm-kitty)$/.test(name)) return 24;
    if (/^(?:eterm|cons25|console|cygwin|dtterm|gnome|hurd|jfbterm|konsole|kterm|mlterm|putty|st)$/.test(name)) return 4;
    if (/ansi|color|linux|direct|^(?:con\d*x\d|rxvt|screen|xterm|vt100|vt220)/.test(name)) return 4;
  }
  return env.COLORTERM ? 4 : 1;
}

export class ReadStream {
  constructor(fd: number) { rejectDescriptor(fd); }
  setRawMode(this:{_handle:{setRawMode(mode:boolean):number};isRaw:boolean;emit(type:string,error:Error):void},mode:boolean) {
    const raw = !!mode;
    const errno = this._handle.setRawMode(raw);
    if (errno) this.emit("error",Object.assign(new Error("setRawMode failed"),{errno,syscall:"setRawMode"}));
    else this.isRaw = raw;
    return this;
  }
}
export class WriteStream extends Writable {
  readonly fd: number;
  declare columns?: number;
  declare rows?: number;
  readonly #readSize: TerminalOutput["size"];

  constructor(fd: number) {
    const terminal = terminalOutput;
    if (fd !== 2 || !terminal) rejectDescriptor(fd);
    super();
    const output = terminal.write;
    this.#readSize = terminal.size;
    // Native bootstrap links this class to net.Socket. Its constructor
    // discards Writable's write option. A terminal never uses socket I/O.
    this._write = (chunk: Uint8Array, _encoding, done) => {
      try { output(chunk); }
      catch (error) { done(error instanceof Error ? error : new Error(String(error))); return; }
      done();
    };
    this._writev = (chunks, done) => {
      try {
        for (const {chunk} of chunks) output(chunk);
      } catch (error) { done(error instanceof Error ? error : new Error(String(error))); return; }
      done();
    };
    this._final = done => done();
    this.fd = fd;
    const size = this.#readSize();
    if (size !== null) {
      this.columns = size[0];
      this.rows = size[1];
    }
  }
  _refreshSize() {
    const oldColumns = this.columns;
    const oldRows = this.rows;
    const size = this.#readSize();
    if (size === null) {
      this.emit("error", Object.assign(new Error("getWindowSize failed"), {syscall: "getWindowSize"}));
      return;
    }
    if (oldColumns !== size[0] || oldRows !== size[1]) {
      this.columns = size[0];
      this.rows = size[1];
      this.emit("resize");
    }
  }
  getWindowSize(this:{columns?:number;rows?:number}) { return [this.columns,this.rows]; }
  getColorDepth(env:Env = process.env) { return colorDepth(env); }
  hasColors(count?: number | Env, env?: Env) {
    if (env === undefined && (count === undefined || (count !== null && typeof count === "object"))) {
      env = count;
      count = 16;
    }
    if (typeof count !== "number")
      throw Object.assign(new TypeError('The "count" argument must be of type number'),{code:"ERR_INVALID_ARG_TYPE"});
    if (!Number.isInteger(count) || count < 2 || count > Number.MAX_SAFE_INTEGER)
      throw Object.assign(new RangeError('The value of "count" is out of range'),{code:"ERR_OUT_OF_RANGE"});
    return count <= 2 ** colorDepth(env === undefined ? process.env : env);
  }
  cursorTo(this:NodeJS.WritableStream,x:number,y?:number|Callback,cb?:Callback) { return cursor.cursorTo(this,x,y,cb); }
  moveCursor(this:NodeJS.WritableStream,x:number,y:number,cb?:Callback) { return cursor.moveCursor(this,x,y,cb); }
  clearLine(this:NodeJS.WritableStream,dir:number,cb?:Callback) { return cursor.clearLine(this,dir,cb); }
  clearScreenDown(this:NodeJS.WritableStream,cb?:Callback) { return cursor.clearScreenDown(this,cb); }
}
Object.defineProperty(WriteStream.prototype,"isTTY",{value:true,writable:true,configurable:true,enumerable:true});
for (const [name,type] of Object.entries({ReadStream,WriteStream})) {
  Object.defineProperty(type,"name",{value:name});
  for (const key of Object.getOwnPropertyNames(type.prototype)) {
    if (key !== "constructor") Object.defineProperty(type.prototype,key,{enumerable:true});
  }
}
