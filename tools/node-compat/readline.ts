// Spec: docs/specs/node-compat.md
import {Readline} from "./cursor.ts";
export {clearLine, clearScreenDown, cursorTo, moveCursor} from "./cursor.ts";
import {EventEmitter} from "node:events";
import {StringDecoder} from "node:string_decoder";
import {abortError, onLine} from "./events.ts";

type Options = {
  input: NodeJS.ReadableStream;
  output?: NodeJS.WritableStream | undefined;
  terminal?: boolean;
  prompt?: string;
  signal?: AbortSignal;
  crlfDelay?: number;
  escapeCodeTimeout?: number;
};

type QuestionOptions = {signal?: AbortSignal};
type Answer = (line: string) => void;

const isBreak = (ch: string | undefined) => ch === "\n" || ch === "\r" || ch === "\u2028" || ch === "\u2029";

class LineReader extends EventEmitter {
  readonly input: NodeJS.ReadableStream;
  readonly output: NodeJS.WritableStream | undefined;
  readonly terminal: boolean;
  readonly #decoder = new StringDecoder("utf8");
  readonly #signal: AbortSignal | undefined;
  readonly #crlfDelay: number;
  #crAt = -Infinity;
  #prompt: string;
  #question: {answer: Answer; cancel?: (error: Error) => void; cleanup: () => void} | undefined;
  declare closed?: boolean;
  declare paused?: boolean;
  #iterator: AsyncIterableIterator<string> | undefined;
  line = "";
  escapeCodeTimeout: number;

  constructor(options: Options | NodeJS.ReadableStream, output?: NodeJS.WritableStream) {
    super();
    const setup: Options = "input" in options ? options : {input: options, output};
    this.terminal = setup.terminal ?? false;
    this.input = setup.input;
    this.output = setup.output;
    this.#prompt = setup.prompt ?? "> ";
    this.#crlfDelay = Math.max(100, setup.crlfDelay ?? 100);
    this.#signal = setup.signal;
    if (setup.escapeCodeTimeout === undefined) {
      this.escapeCodeTimeout = 500;
    } else if (typeof setup.escapeCodeTimeout !== "number" || !Number.isFinite(setup.escapeCodeTimeout)) {
      throw Object.assign(new TypeError("The property 'input.escapeCodeTimeout' is invalid. Received 500"), {code: "ERR_INVALID_ARG_VALUE"});
    } else {
      this.escapeCodeTimeout = setup.escapeCodeTimeout;
    }
    if (this.#signal?.aborted) {
      process.nextTick(this.#onClose);
      return;
    }
    this.#signal?.addEventListener("abort", this.#onClose, {once: true});
    this.input.on("error", this.#fail);
    this.input.on("end", this.#end);
    this.input.on("data", this.#data);
  }

  #fail = (error: Error) => this.emit("error", error);
  #end = () => {
    this.line += this.#decoder.end();
    if (this.line) this.#emitLine();
    this.close();
  };
  #emitLine() {
    const line = this.line;
    this.line = "";
    const request = this.#question;
    if (request) {
      this.#question = undefined;
      request.cleanup();
      request.answer(line);
    } else this.emit("line", line);
  }
  #data = (chunk: string | Buffer) => {
    const text = typeof chunk === "string" ? chunk : this.#decoder.write(chunk);
    if (!text) return;
    let start = text[0] === "\n" && this.#crAt !== -Infinity && performance.now() - this.#crAt <= this.#crlfDelay ? 1 : 0;
    this.#crAt = -Infinity;
    for (let i = start; i < text.length && !this.closed; i++) {
      if (this.terminal && text[i] !== "\n" && text[i] !== "\r") {
        if (text[i] === "\x04") { this.endInput(); return; }
        if (text[i] === "\x7f" || text[i] === "\b") {
          if (this.line) {
            this.line = Array.from(this.line).slice(0,-1).join("");
            this.output?.write("\b \b");
          }
        } else if (text[i] === "\x03") {
          this.line = "";
          this.emit("SIGINT");
        } else if (text[i] !== "\x04") {
          const char = String.fromCodePoint(text.codePointAt(i)!);
          this.line += char;
          this.output?.write(char);
          i += char.length - 1;
        }
        start = i + 1;
        continue;
      }
      if (!isBreak(text[i])) continue;
      if (this.terminal) this.output?.write("\r\n");
      this.line += text.slice(start, i);
      if (text[i] === "\r") {
        if (text[i + 1] === "\n") i++;
        else if (i === text.length - 1) this.#crAt = performance.now();
      }
      start = i + 1;
      this.#emitLine();
    }
    if (!this.closed) this.line += text.slice(start);
  };
  protected endInput() { if (!this.line) this.close(); }
  #onClose = () => this.close();
  close() {
    if (this.closed) return;
    this.pause();
    this.closed = true;
    this.input.removeListener("error", this.#fail);
    this.input.removeListener("end", this.#end);
    this.input.removeListener("data", this.#data);
    this.#signal?.removeEventListener("abort", this.#onClose);
    this.#question?.cleanup();
    this.#question?.cancel?.(new Error("readline closed"));
    this.#question = undefined;
    this.emit("close");
  }
  [Symbol.dispose]() { this.close(); }
  setPrompt(prompt: string) { this.#prompt = prompt; }
  getPrompt() { return this.#prompt; }
  prompt() { this.resume(); this.output?.write(this.#prompt); }
  write(data: string | Buffer) { this.resume(); this.#data(data); }
  pause() {
    if (this.closed) throw Object.assign(new Error("readline was closed"), {code: "ERR_USE_AFTER_CLOSE"});
    if (this.paused) return;
    this.input.pause();
    this.paused = true;
    this.emit("pause");
    return this;
  }
  resume() {
    if (this.closed) throw Object.assign(new Error("readline was closed"), {code: "ERR_USE_AFTER_CLOSE"});
    if (!this.paused) return;
    this.input.resume();
    this.paused = false;
    this.emit("resume");
    return this;
  }
  [Symbol.asyncIterator]() {
    return this.#iterator ??= onLine(this);
  }
  protected ask(prompt: string, options: QuestionOptions, answer: Answer, cancel?: (error: Error) => void) {
    if (this.closed || this.#question) {
      throw Object.assign(new Error("Question unavailable"), {code: "ERR_USE_AFTER_CLOSE"});
    }
    const {signal} = options;
    if (signal?.aborted) { cancel?.(abortError(signal)); return; }
    const abort = () => {
      this.#question = undefined;
      if (signal) cancel?.(abortError(signal));
    };
    signal?.addEventListener("abort", abort, {once: true});
    this.#question = {answer, ...(cancel && {cancel}), cleanup: () => signal?.removeEventListener("abort", abort)};
    this.output?.write(prompt);
    this.resume();
  }
}

export class Interface extends LineReader {
  question(prompt: string, options: QuestionOptions | Answer, callback?: Answer) {
    const answer = typeof options === "function" ? options : callback;
    if (!answer) throw new TypeError("Expected question callback");
    this.ask(prompt, typeof options === "function" ? {} : options, answer);
  }
}

class PromiseInterface extends LineReader {
  question(prompt: string, options: QuestionOptions = {}) {
    return new Promise<string>((resolve, reject) => this.ask(prompt, options, resolve, reject));
  }
}

export const createInterface = (...args: ConstructorParameters<typeof LineReader>) => new Interface(...args);
export const promises = {
  Readline,
  Interface: PromiseInterface,
  createInterface: (...args: ConstructorParameters<typeof LineReader>) => new PromiseInterface(...args),
};

const listening = new WeakSet<NodeJS.ReadableStream>();
const keys: Record<string,string> = {
  "\r":"return","\n":"enter","\t":"tab","\b":"backspace","\x7f":"backspace"," ":"space","\x1b":"escape",
};
const escapeKeys: Record<string,string> = {
  "[A":"up","[B":"down","[C":"right","[D":"left","[H":"home","[F":"end","[Z":"tab",
  "[1~":"home","[2~":"insert","[3~":"delete","[4~":"end","[5~":"pageup","[6~":"pagedown",
  "[7~":"home","[8~":"end","OP":"f1","OQ":"f2","OR":"f3","OS":"f4","[15~":"f5","[17~":"f6",
  "[18~":"f7","[19~":"f8","[20~":"f9","[21~":"f10","[23~":"f11","[24~":"f12",
  "[200~":"paste-start","[201~":"paste-end",
};
export function emitKeypressEvents(stream: NodeJS.ReadableStream, options?: {escapeCodeTimeout?: number}) {
  if (listening.has(stream)) return;
  listening.add(stream);
  const decoder = new StringDecoder("utf8");
  let pending = "";
  let timeout: NodeJS.Timeout | undefined;
  const escape = "\x1b";
  function emit(sequence: string) {
    const meta = sequence.startsWith(escape);
    const ch = meta && sequence.length > 1 ? sequence.slice(1) : sequence;
    const special = /^([O[])(\d*)(?:;(\d+))?([~a-zA-Z])$/.exec(ch);
    if (special) {
      const modifier = Number(special[3] ?? 1)-1;
      const code = special[1]!+(special[4] === "~" ? special[2] : "")+special[4];
      const name = escapeKeys[code] ?? (code.startsWith("O") ? escapeKeys["["+code.slice(1)] : undefined);
      stream.emit("keypress",undefined,{sequence,name:name ?? "undefined",code,
        ctrl:!!(modifier & 4),meta:!!(modifier & 10),shift:!!(modifier & 1) || code === "[Z"});
      return;
    }
    const ctrl = ch.charCodeAt(0) < 32 && !keys[ch];
    const name = keys[ch] ?? (ctrl ? String.fromCharCode(ch.charCodeAt(0)+96) :
      /^[a-z0-9]$/i.test(ch) ? ch.toLowerCase() : undefined);
    stream.emit("keypress",meta ? undefined : ch,{sequence,name,ctrl,meta,shift:/^[A-Z]$/.test(ch)});
  }
  function flush() {
    if (pending) {
      const sequence = pending;
      pending = "";
      emit(sequence);
    }
  }
  function read(data: Uint8Array | string) {
    clearTimeout(timeout);
    if (!stream.listenerCount("keypress")) {
      stream.removeListener("data",read);
      stream.on("newListener",attach);
      pending = "";
      return;
    }
    for (const char of typeof data === "string" ? data : decoder.write(Buffer.from(data))) {
      pending += char;
      if (pending === escape || /^\x1b[O[]([0-9;]{0,24})$/.test(pending)) continue;
      flush();
    }
    if (pending) timeout = setTimeout(flush,options?.escapeCodeTimeout ?? 500);
  }
  function attach(event: string | symbol) {
    if (event !== "keypress") return;
    stream.removeListener("newListener",attach);
    stream.on("data",read);
  }
  if (stream.listenerCount("keypress")) attach("keypress");
  else stream.on("newListener",attach);
}
