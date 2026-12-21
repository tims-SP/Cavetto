// Spec: docs/specs/node-compat.md
import {Readline} from "./cursor.ts";
export {clearLine, clearScreenDown, cursorTo, moveCursor} from "./cursor.ts";
import {EventEmitter} from "node:events";
import {StringDecoder} from "node:string_decoder";
import {abortError, onLine} from "./events.ts";
import {columns, displayPosition} from "./readline-display.ts";

type CompleterResult = [string[], string];
type Completer = (line: string, callback: (error: Error | null, result?: CompleterResult) => void) => void | CompleterResult | Promise<CompleterResult>;

type Options = {
  input: NodeJS.ReadableStream;
  output?: NodeJS.WritableStream | undefined;
  terminal?: boolean;
  prompt?: string;
  signal?: AbortSignal;
  crlfDelay?: number;
  escapeCodeTimeout?: number;
  completer?: Completer;
};

type QuestionOptions = {signal?: AbortSignal};
type Answer = (line: string) => void;

const isBreak = (ch: string | undefined) => ch === "\n" || ch === "\r" || ch === "\u2028" || ch === "\u2029";

class LineReader extends EventEmitter {
  readonly input: NodeJS.ReadableStream;
  readonly output: NodeJS.WritableStream | undefined;
  readonly terminal: boolean;
  readonly #decoder = new StringDecoder("utf8");
  readonly #dumb: boolean;
  readonly #signal: AbortSignal | undefined;
  readonly #crlfDelay: number;
  #crAt = -Infinity;
  #prompt: string;
  #completer: Completer | undefined;
  #tabCount = 0;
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
    this.#dumb = process.env.TERM === "dumb";
    this.input = setup.input;
    this.output = setup.output;
    this.#prompt = setup.prompt ?? "> ";
    this.#completer = setup.completer;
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
    if (this.terminal) {
      this.#setRawMode(true);
      emitKeypressEvents(this.input, this);
      this.input.on("keypress", this.#keypress);
    } else {
      this.input.on("data", this.#data);
    }
    this.input.resume();
  }

  #setRawMode = (mode: boolean) => {
    const input = this.input as NodeJS.ReadableStream & {setRawMode?: (mode: boolean) => void};
    input.setRawMode?.(mode);
  };

  #keypress = (text: string | undefined) => {
    if (text) this.#data(text);
  };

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
      if (text[i] !== "\t") this.#tabCount = 0;
      if (this.terminal && (this.#dumb ? text[i] !== "\n" && text[i] !== "\r" : !isBreak(text[i]))) {
        if (text[i] === "\x04") { this.endInput(); return; }
        if (text[i] === "\t" && this.#completer) {
          this.#complete();
          start = i + 1;
          continue;
        }
        if (text[i] === "\x15") {
          this.line = "";
          this.output?.write("\r\x1b[0J" + this.#prompt);
          start = i + 1;
          continue;
        }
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
  #refreshLine() {
    this.output?.write("\x1b[1G\x1b[0J" + this.#prompt + this.line);
    const pos = displayPosition(this.#prompt + this.line, this.columns, 8);
    this.output?.write("\x1b[" + (pos.cols + 1) + "G");
  }
  get columns() {
    const output = this.output as {columns?: number} | undefined;
    return output?.columns ?? Infinity;
  }
  #complete() {
    if (!this.#completer) return;
    const line = this.line;
    this.pause();
    let settled = false;
    const settle = (error: Error | null | undefined, result?: CompleterResult) => {
      if (settled) return;
      settled = true;
      this.resume();
      if (error) {
        const label = String(error);
        const stack = error.stack;
        const detail = !stack || stack.startsWith(label) ? stack || label : label + "\n" + stack;
        this.output?.write("Tab completion error: " + detail);
        return;
      }
      if (!result) return;
      const [hits, complete] = result;
      if (hits.length === 1) {
        this.#tabCount = 0;
        const hit = hits[0]!;
        if (hit.startsWith(complete) && complete === line) {
          const extra = hit.slice(complete.length);
          if (extra) {
            this.line += extra;
            this.output?.write(extra);
          }
          return;
        }
        this.line = line.slice(0, line.length - complete.length) + hit;
        this.#refreshLine();
        return;
      }
      if (hits.length > 1) {
        let prefix = hits[0]!;
        for (const hit of hits) {
          let i = 0;
          while (i < prefix.length && i < hit.length && prefix[i] === hit[i]) i++;
          prefix = prefix.slice(0, i);
        }
        this.#tabCount++;
        if (prefix.startsWith(complete) && prefix.length > complete.length) {
          const extra = prefix.slice(complete.length);
          this.line += extra;
          this.output?.write(extra);
          return;
        }
        if (this.#tabCount > 1) {
          this.#writeCompletions(hits);
          this.#tabCount = 0;
        }
        return;
      }
      this.#tabCount = 0;
    };
    const callback = (error: Error | null, result?: CompleterResult) => settle(error, result);
    let returned: void | CompleterResult | Promise<CompleterResult>;
    try {
      returned = this.#completer(line, callback);
    } catch (error) {
      settle(error as Error);
      return;
    }
    if (returned && !Array.isArray(returned) && typeof returned.then === "function") {
      returned.then(
        (result) => settle(null, result),
        (error) => settle(error as Error),
      );
      return;
    }
    if (Array.isArray(returned)) settle(null, returned);
    // A callback-style completer may still be pending here.
  }
  #writeCompletions(hits: string[]) {
    const output = this.output;
    if (!output) return;
    output.write("\r\n");
    const width = this.columns;
    const sizes = hits.map((hit) => columns(hit));
    if (width === Infinity) {
      for (const hit of hits) output.write(hit + "\r\n");
    } else {
      const max = sizes.reduce((m, s) => (s > m ? s : m), 0);
      const step = max + 2;
      const perRow = Math.max(1, Math.floor(width / step));
      const last = hits.length - 1;
      for (let i = 0; i <= last; i++) {
        output.write(hits[i]!);
        if (i === last) break;
        output.write((i + 1) % perRow === 0 ? "\r\n" : " ".repeat(step - sizes[i]!));
      }
      output.write("\r\n");
    }
    output.write("\r\n");
    this.#refreshLine();
  }
  getCursorPos() {
    const prompt = this.#prompt;
    const text = prompt + this.line;
    const pos = displayPosition(text, this.columns, 8);
    return {cols: pos.cols, rows: pos.rows};
  }
  protected endInput() { if (!this.line) this.close(); }
  #onClose = () => this.close();
  close() {
    if (this.closed) return;
    this.pause();
    this.closed = true;
    this.input.removeListener("error", this.#fail);
    this.input.removeListener("end", this.#end);
    this.input.removeListener("data", this.#data);
    if (this.terminal) {
      this.input.removeListener("keypress", this.#keypress);
      this.#setRawMode(false);
    }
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
  write(data: string | Buffer | null, key?: {ctrl?:boolean; name?:string}) {
    this.resume();
    if (this.terminal && key?.ctrl && key.name === "u") this.#data("\x15");
    else if (data !== null) this.#data(data);
  }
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
  "[A":"up","[B":"down","[C":"right","[D":"left","[E":"clear","[F":"end","[G":"home","[H":"home","[Z":"tab",
  "[a":"up","[b":"down","[c":"right","[d":"left","[e":"clear",
  "OA":"up","OB":"down","OC":"right","OD":"left","OE":"clear","OF":"end","OH":"home",
  "Oa":"up","Ob":"down","Oc":"right","Od":"left","Oe":"clear",
  "[P":"f1","[Q":"f2","[R":"f3","[S":"f4",
  "[1~":"home","[2~":"insert","[3~":"delete","[4~":"end","[5~":"pageup","[6~":"pagedown",
  "[7~":"home","[8~":"end","[11~":"f1","[12~":"f2","[13~":"f3","[14~":"f4",
  "[[A":"f1","[[B":"f2","[[C":"f3","[[D":"f4","[[E":"f5","[[5~":"pageup","[[6~":"pagedown",
  "OP":"f1","OQ":"f2","OR":"f3","OS":"f4","[15~":"f5","[17~":"f6",
  "[18~":"f7","[19~":"f8","[20~":"f9","[21~":"f10","[22~":"f11","[23~":"f11","[24~":"f12",
  "[2$":"insert","[2^":"insert","[3$":"delete","[3^":"delete",
  "[5$":"pageup","[5^":"pageup","[6$":"pagedown","[6^":"pagedown",
  "[7$":"home","[7^":"home","[8$":"end","[8^":"end",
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
    let meta = false;
    let ch = sequence;
    if (ch.startsWith(escape) && ch.length > 1) {
      meta = true;
      ch = ch.slice(1);
      if (ch.startsWith(escape) && ch.length > 1) ch = ch.slice(1);
    }
    const special = /^(\[\[?|O)(\d*)(?:;(\d+))?([~a-zA-Z^$])$/.exec(ch);
    if (special) {
      const prefix = special[1]!;
      const num = special[2]!;
      const suffix = special[4]!;
      const keepNum = suffix === "~" || suffix === "^" || suffix === "$" || suffix === "m";
      const code = prefix + (keepNum ? num : "") + suffix;
      const modifier = Math.max(0, Number(special[3] ?? (keepNum ? 1 : num || 1)) - 1);
      const ctrl = !!(modifier & 4) || suffix === "^" || (prefix === "O" && /^[a-e]$/.test(suffix));
      const shift = !!(modifier & 1) || suffix === "$" || (prefix === "[" && (/^[a-e]$/.test(suffix) || suffix === "Z"));
      const name = escapeKeys[code] ?? (code.startsWith("O") ? escapeKeys["["+code.slice(1)] : undefined);
      stream.emit("keypress", undefined, {sequence, name: name ?? "undefined", code, ctrl, meta: !!(modifier & 10), shift});
      return;
    }
    if (ch === escape) {
      stream.emit("keypress", undefined, {sequence, name: "escape", ctrl: false, meta: true, shift: false});
      return;
    }
    const ctrl = ch.charCodeAt(0) < 32 && !keys[ch];
    const name = keys[ch] ?? (ctrl ? String.fromCharCode(ch.charCodeAt(0)+96) :
      /^[a-z0-9]$/i.test(ch) ? ch.toLowerCase() : undefined);
    stream.emit("keypress", meta ? undefined : ch, {sequence, name, ctrl, meta, shift: /^[A-Z]$/.test(ch)});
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
      if (pending === escape || /^\x1b[O[]([0-9;]{0,24})$/.test(pending) || /^\x1b\[\[([0-9;]{0,24})$/.test(pending)) continue;
      if (pending === escape + escape) continue;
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
