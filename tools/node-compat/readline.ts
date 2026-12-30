// Spec: docs/specs/node-compat.md
import {inspect, promisify} from "node:util";
import {received} from "./argument-errors.ts";
import {TerminalEditor, commandErrored, completionPrefix, continueLine, editKey, submittedCursor} from "./readline-editor.ts";
import {LineHistory, type LineHistoryOptions} from "./readline-history.ts";
import {clearScreenDown, cursorTo, moveCursor, Readline} from "./cursor.ts";
export {clearLine, clearScreenDown, cursorTo, moveCursor} from "./cursor.ts";
import {EventEmitter} from "node:events";
import {StringDecoder} from "node:string_decoder";
import {abortError, onLine} from "./event-iterator.ts";
import {invalidArg, watchAbort} from "./event-abort-listener.ts";
import {columns, displayPosition} from "./readline-display.ts";

type CompleterResult = [string[], string];
type Completer = (line: string, callback: (error: Error | null, result?: CompleterResult) => void) => void | CompleterResult | Promise<CompleterResult>;

export type EditKey = Parameters<TerminalEditor["edit"]>[0];
type Options = LineHistoryOptions & {
  tabSize?: number;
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

function validateEditingOptions(setup: {completer?: unknown; tabSize?: unknown}): void {
  if (setup.completer !== undefined && typeof setup.completer !== "function") {
    throw Object.assign(new TypeError("The argument 'completer' is invalid. Received " + inspect(setup.completer)), {
      code: "ERR_INVALID_ARG_VALUE",
    });
  }

  const tabSize = setup.tabSize;
  if (tabSize !== undefined) {
    if (typeof tabSize !== "number") {
      throw Object.assign(new TypeError('The "tabSize" argument must be of type number. Received ' + received(tabSize)), {
        code: "ERR_INVALID_ARG_TYPE",
      });
    }
    if (!Number.isInteger(tabSize)) {
      throw Object.assign(new RangeError(`The value of "tabSize" is out of range. It must be an integer. Received ${inspect(tabSize, {colors: false})}`), {
        code: "ERR_OUT_OF_RANGE",
      });
    }
    if (tabSize < 1 || tabSize > 4_294_967_295) {
      throw Object.assign(new RangeError(`The value of "tabSize" is out of range. It must be >= 1 && <= 4294967295. Received ${inspect(tabSize, {colors: false})}`), {
        code: "ERR_OUT_OF_RANGE",
      });
    }
  }
}

// A stream or signal may throw from a remover. Finish the other releases
// and close notification while preserving the first failure.
function releaseAll(actions: (() => void)[], failure?: {error: unknown}) {
  for (const action of actions) {
    try { action(); }
    catch (error) { failure ??= {error}; }
  }
  if (failure) throw failure.error;
}

function watchQuestion(signal: AbortSignal, clear: () => void, reject?: (reason: unknown) => void) {
  if (typeof signal !== "object" || !("aborted" in signal)) {
    throw invalidArg('The "signal" argument must be an instance of AbortSignal. Received ' + received(signal));
  }
  let active = true;
  let remove: (() => void) | undefined;
  const release = () => {
    active = false;
    const detach = remove;
    remove = undefined;
    detach?.();
  };
  const onAbort = () => {
    if (!active) return;
    active = false;
    releaseAll([clear, release, () => {
      if (!reject) return;
      let reason: unknown;
      try { reason = abortError(signal); }
      catch (error) { reason = error; }
      reject(reason);
    }]);
  };
  try {
    remove = watchAbort(signal, onAbort);
    // A foreign signal can abort while it is installing the listener.
    if (!active) release();
    else if (signal.aborted) onAbort();
  } catch (error) {
    releaseAll([release], {error});
  }
  return {release, get active() { return active; }};
}

class LineReader extends EventEmitter {
  readonly input: NodeJS.ReadableStream;
  readonly output: NodeJS.WritableStream | undefined;
  readonly terminal: boolean;
  readonly #decoder = new StringDecoder("utf8");
  readonly #dumb: boolean;
  readonly #releases: (() => void)[] = [];
  #closing = false;
  readonly crlfDelay: number;
  #crAt = -Infinity;
  #prompt: string;
  completer: Completer | undefined;
  isCompletionEnabled = true;
  _sawKeyPress = false;
  #lastWasTab = false;
  #question: {prompt: string; answer: Answer} | undefined;
  #questionReject: ((error: Error) => void) | undefined;
  #nonterminalCursor: number | undefined;
  declare closed?: boolean;
  declare paused?: boolean;
  #iterator: AsyncIterableIterator<string> | undefined;
  readonly #editor = new TerminalEditor();
  readonly #history: LineHistory;
  #prefix: string | undefined;
  #submittedCursor: number | undefined;
  #previousRows = 0;
  #verticalColumn: number | undefined;
  protected [commandErrored] = false;
  protected get [submittedCursor]() { return this.#submittedCursor; }
  tabSize: number;
  get line() { return this.#editor.line; }
  set line(value: string) { this.#editor.reset(value); }
  get cursor(): number | undefined { return this.terminal ? this.#editor.cursor : this.#nonterminalCursor; }
  set cursor(value: number) {
    if (this.terminal) this.#editor.cursor = value;
    else this.#nonterminalCursor = value;
  }
  get history() { return this.#history.history; }
  set history(value: string[]) { this.#history.history = value; }
  get historyIndex() { return this.#history.historyIndex; }
  set historyIndex(value: number) { this.#history.historyIndex = value; }
  get historySize() { return this.#history.historySize; }
  set historySize(value: number) { this.#history.historySize = value; }
  get removeHistoryDuplicates() { return this.#history.removeHistoryDuplicates; }
  set removeHistoryDuplicates(value: boolean) { this.#history.removeHistoryDuplicates = value; }
  escapeCodeTimeout: number;

  constructor(options: Options | NodeJS.ReadableStream, output?: NodeJS.WritableStream,
              completer?: Completer, terminal?: boolean) {
    super();
    const setup: Options = "input" in options ? options : {
      input: options, output,
      ...(completer !== undefined && {completer}),
      ...(terminal !== undefined && {terminal}),
    };
    this.#history = new LineHistory(setup);
    validateEditingOptions(setup);
    this.tabSize = setup.tabSize ?? 8;
    this.terminal = setup.terminal === undefined ?
      !!(setup.output as {isTTY?: boolean} | undefined)?.isTTY : !!setup.terminal;
    this.#dumb = process.env.TERM === "dumb";
    this.input = setup.input;
    this.output = setup.output;
    this.#prompt = setup.prompt ?? "> ";
    this.completer = setup.completer;
    this.crlfDelay = Math.max(100, setup.crlfDelay || 100);
    const signal = setup.signal;
    if (signal !== undefined && (signal === null || typeof signal !== "object" || !("aborted" in signal))) {
      throw Object.assign(new TypeError('The "signal" argument must be an instance of AbortSignal. Received ' + received(signal)), {code:"ERR_INVALID_ARG_TYPE"});
    }
    if (setup.escapeCodeTimeout === undefined) {
      this.escapeCodeTimeout = 500;
    } else if (typeof setup.escapeCodeTimeout !== "number" || !Number.isFinite(setup.escapeCodeTimeout)) {
      throw Object.assign(new TypeError("The property 'input.escapeCodeTimeout' is invalid. Received 500"), {code: "ERR_INVALID_ARG_VALUE"});
    } else {
      this.escapeCodeTimeout = setup.escapeCodeTimeout;
    }
    const listen = <T extends unknown[]>(target: NodeJS.EventEmitter, event: string, fn: (...args: T) => void) => {
      // An overridden on() can install its listener and then throw.
      this.#releases.push(() => target.removeListener(event, fn));
      target.on(event, fn);
    };
    let rollback = false;
    let undoKeys: (() => void) | undefined;
    try {
      listen(this.input, "error", this.#fail);
      listen(this.input, "end", this.#end);
      if (this.terminal) {
        const tty = this.input as NodeJS.ReadableStream & {isRaw?: boolean; setRawMode?: (mode: boolean) => void};
        const setRaw = tty.setRawMode?.bind(tty);
        if (setRaw) {
          const wasRaw = !!tty.isRaw;
          this.#releases.push(() => setRaw(rollback && wasRaw));
          setRaw(true);
        }
        undoKeys = installKeypress(this.input, this);
        listen(this.input, "keypress", this.#keypress);
        // Web REPL also accepts a minimal writer with no event interface.
        if (typeof this.output?.on === "function" && typeof this.output.removeListener === "function") {
          listen(this.output, "resize", this.#resize);
        }
      } else {
        listen(this.input, "data", this.#data);
      }
      if (signal?.aborted) process.nextTick(this.#onClose);
      else if (signal) {
        const remove = watchAbort(signal, this.#onClose);
        if (this.closed) { remove(); return; }
        this.#releases.push(remove);
        if (signal.aborted) process.nextTick(this.#onClose);
      }
      if (!this.closed) this.input.resume();
    } catch (error) {
      rollback = true;
      this.closed = true;
      const releases = this.#releases.splice(0).reverse();
      if (undoKeys) releases.push(undoKeys);
      releaseAll(releases, {error});
    }
  }

  #resize = () => { if (!this.closed) this.#refreshLine(); };

  #moveVertical(down: boolean) {
    const line = this.line;
    const cursor = this.#editor.cursor;
    const start = line.slice(0, cursor).lastIndexOf("\n") + 1;
    const end = line.indexOf("\n", cursor);
    if (down ? end < 0 : start === 0) return false;

    // Keep a preferred visual column when a shorter row forces the cursor
    // to its end. A tab or a wide code point must remain a single edit unit.
    const prefix = start === 0 ? this.#prompt : "| ";
    const preferred = this.#verticalColumn ??=
      displayPosition(prefix + line.slice(start, cursor), Infinity, this.tabSize).cols;
    const next = down ? end + 1 : line.slice(0, start - 1).lastIndexOf("\n") + 1;
    const limit = down ? line.indexOf("\n", next) : start - 1;
    let column = next === 0 ? displayPosition(this.#prompt, Infinity, this.tabSize).cols : 2;
    let offset = next;
    for (const ch of line.slice(next, limit === -1 ? undefined : limit)) {
      const width = ch === "\t" ? this.tabSize - column % this.tabSize : columns(ch);
      if (column + width > preferred) break;
      column += width;
      offset += ch.length;
    }
    this.cursor = offset;
    this.#refreshLine();
    return true;
  }

  protected [editKey](key: EditKey, repeatTab = true): boolean {
    const {name} = key;
    if (!key.meta || name !== "y") this.#editor.cancelYank();
    const previousTab = this.#lastWasTab;
    this.#lastWasTab = name === "tab";
    if (name !== "enter") this.#crAt = -Infinity;
    const ctrl = !!key.ctrl;
    const search = (name === "up" || name === "down") && !ctrl && !key.meta && !key.shift;
    if (search && this.line.includes("\n") && this.#moveVertical(name === "down")) return true;
    this.#verticalColumn = undefined;
    if (!search && this.#prefix !== undefined) {
      this.#prefix = undefined;
      if (this.historyIndex === this.history.length) this.historyIndex = -1;
    }
    if (name === "enter" || name === "return") return false;
    if (name === "tab" && !ctrl && !key.meta && this.completer && this.isCompletionEnabled) {
      this.#complete(repeatTab && previousTab);
      return true;
    }
    if (name === "up" || name === "down" || (ctrl && (name === "p" || name === "n"))) {
      const dir = name === "up" || name === "p" ? "up" : "down";
      if (search && this.#prefix === undefined && !this.line.includes("\n")) {
        this.#prefix = this.line.slice(0, this.cursor);
      }
      const prefix = this.#prefix ?? "";
      const next = this.#history.navigate(dir, this.line, prefix);
      if (next === undefined) return true;
      this.#editor.replaceFromHistory(next);
      this.#refreshLine();
      return true;
    }
    if (ctrl && name === "d" && this.line.length === 0) {
      this.endInput();
      return true;
    }
    if (ctrl && name === "c") {
      if (!this.emit("SIGINT")) this.#interrupt("C");
      return true;
    }
    if (ctrl && name === "l") {
      if (this.output) {
        cursorTo(this.output, 0, 0);
        clearScreenDown(this.output);
        this.#previousRows = 0;
        this.#refreshLine();
      }
      return true;
    }
    const oldLine = this.line;
    const oldCursor = this.cursor;
    const changed = this.#editor.edit(key);
    if (!changed) return false;
    if (!this.output) return true;
    const oldCursorPos = this.#position(oldLine.slice(0,oldCursor));
    const newCursorPos = this.getCursorPos();
    if (oldCursorPos.rows === newCursorPos.rows && this.line === oldLine) {
      moveCursor(this.output, newCursorPos.cols - oldCursorPos.cols, 0);
    } else {
      this.#refreshLine();
    }
    return true;
  }

  #keypress = (text: string | undefined, key?: EditKey) => {
    if (!key) this.#lastWasTab = false;
    if ((!key || this.#dumb) && !(key?.meta && key.name === "y")) this.#editor.cancelYank();
    if (!this.#dumb && key && this[editKey](key)) return;
    if (text) this.#data(text, true);
  };

  #fail = (error: Error) => this.emit("error", error);
  #end = () => {
    this.line += this.#decoder.end();
    // EOF publishes an incomplete line directly. Only a line delimiter
    // delivers an answer to question().
    if (this.line) this.emit("line", this.line);
    this.close();
  };
  #emitLine() {
    let line = this.line;
    const cursor = this.cursor;
    if (this.terminal && this.#history.add(line, this[commandErrored])) {
      // Node's terminal line event keeps the history record's CR separators
      // in the original order. Editing and recalling use LF internally.
      line = line.replaceAll("\n", "\r");
      this.emit("history", this.history);
    }
    this.#prefix = undefined;
    if (this.terminal) this.clearLine();
    else this.line = "";
    const request = this.#question;
    if (request) {
      this.#question = undefined;
      releaseAll([() => this.setPrompt(request.prompt), () => request.answer(line)]);
    } else {
      // A line listener can submit another line synchronously (REPL .load).
      const previous = this.#submittedCursor;
      this.#submittedCursor = cursor;
      try { this.emit("line", line); }
      finally { this.#submittedCursor = previous; }
    }
  }
  #data = (chunk: string | Buffer, keypress = false) => {
    const text = typeof chunk === "string" ? chunk : this.#decoder.write(chunk);
    if (!text) {
      if (!this.terminal && this.#crAt !== -Infinity && performance.now() - this.#crAt <= this.crlfDelay) {
        this.#crAt = -Infinity;
      }
      return;
    }
    this.#verticalColumn = undefined;
    let start = text[0] === "\n" && this.#crAt !== -Infinity && performance.now() - this.#crAt <= this.crlfDelay ? 1 : 0;
    this.#crAt = -Infinity;
    const rawTerminalWrite = this.terminal && !this.#dumb && !keypress;
    let segmentStart = start;
    for (let i = start; i < text.length && !this.closed; i++) {
      if (this.terminal && (this.#dumb ? text[i] !== "\n" && text[i] !== "\r" : !isBreak(text[i]))) {
        if (keypress && text[i] === "\x04") { this.endInput(); return; }
        if (keypress && text[i] === "\x15") {
          this.line = "";
          this.output?.write("\r\x1b[0J" + this.#prompt);
          start = i + 1;
          continue;
        }
        if (keypress && (text[i] === "\x7f" || text[i] === "\b")) {
          if (this.line) {
            this.line = Array.from(this.line).slice(0,-1).join("");
            this.output?.write("\b \b");
          }
        } else if (keypress && text[i] === "\x03") {
          this.line = "";
          this.emit("SIGINT");
        } else {
          // A single write in the middle of a line triggers one redraw.
          let end = i + 1;
          if (!keypress) {
            while (end < text.length && !isBreak(text[end])) end++;
          } else if (text.codePointAt(i)! > 0xffff) {
            end++;
          }
          this.#insert(text.slice(i, end));
          i = end - 1;
        }
        start = i + 1;
        continue;
      }
      if (!isBreak(text[i])) continue;
      // In a raw write, even empty slices on either side of a separator
      // reach the application's Writable. Decoded Enter keys only emit CRLF.
      if (rawTerminalWrite && i === segmentStart) this.output?.write("");
      // Assigning even an empty suffix resets the editable cursor to EOF.
      if (i > start) this.line += text.slice(start, i);
      if (text[i] === "\r") {
        if (text[i + 1] === "\n") i++;
        else if (i === text.length - 1) this.#crAt = performance.now();
      }
      start = i + 1;
      segmentStart = start;
      this.#emitLine();
    }
    if (rawTerminalWrite && segmentStart === text.length && !this.closed) this.output?.write("");
    if (!this.closed && start < text.length) this.line += text.slice(start);
  };
  #render(line: string) {
    return this.#prompt + (this.terminal ? line.replaceAll("\n", "\n| ") : line);
  }
  #position(line: string) {
    return displayPosition(this.#render(line), this.columns, this.tabSize);
  }
  // Enter already moved the terminal past the end of the submitted line.
  // A recoverable command reopens it for editing at the saved UTF-16 offset.
  protected [continueLine](line: string, cursor: number) {
    const pending = this.line;
    const pendingCursor = this.cursor ?? pending.length;
    this.line = line.slice(0, cursor) + "\n" + pending + line.slice(cursor);
    this.cursor = cursor + 1 + pendingCursor;
    const position = this.getCursorPos();
    this.#previousRows = position.rows;
    const output = this.output;
    if (!output) return;
    if (cursor === line.length && !pending) {
      output.write("| ");
      return;
    }
    const end = this.#position(this.line);
    moveCursor(output, 0, -this.#position(line).rows - 1);
    clearScreenDown(output);
    output.write(this.#render(this.line.slice(0, this.cursor)));
    output.write(this.line.slice(this.cursor).replaceAll("\n", "\n| "));
    moveCursor(output, position.cols - end.cols, position.rows - end.rows);
  }
  #refreshLine() {
    const output = this.output;
    if (!output) return;
    if (this.#previousRows) moveCursor(output, 0, -this.#previousRows);
    output.write("\x1b[1G");
    output.write("\x1b[0J");
    output.write(this.#render(this.line));
    const cursor = this.getCursorPos();
    const end = this.cursor === this.line.length ? cursor : this.#position(this.line);
    if (end.cols === 0) output.write(" ");
    output.write("\x1b[" + (cursor.cols + 1) + "G");
    if (end.rows > cursor.rows) moveCursor(output, 0, cursor.rows - end.rows);
    this.#previousRows = cursor.rows;
  }
  get columns() {
    const output = this.output as {columns?: number} | undefined;
    return output?.columns ?? Infinity;
  }
  #insert(text: string) {
    const append = this.#editor.cursor === this.line.length;
    const redraw = this.isCompletionEnabled && !this.#dumb;
    // At finite terminal widths even appending can cross a visual row.
    // Use the position before the edit when rewinding for a full redraw.
    const rows = redraw && append && (Number.isFinite(this.columns) || text.includes("\n"))
      ? this.getCursorPos().rows : undefined;
    this.#editor.insert(text);
    if (rows !== undefined) this.#previousRows = rows;
    if (redraw && (!append || (rows !== undefined && this.getCursorPos().rows > rows))) {
      this.#refreshLine();
    } else {
      this.output?.write(text);
    }
  }
  #applyCompletion(prefix: string, complete: string): boolean {
    if (complete.startsWith(prefix)) return false;
    if (prefix.startsWith(complete)) {
      this.#insert(prefix.slice(complete.length));
    } else {
      this.#editor.replaceBeforeCursor(complete.length, prefix);
      this.#refreshLine();
    }
    return true;
  }
  #complete(previousTab: boolean) {
    if (!this.completer) return;
    this.pause();
    const line = this.line.slice(0, this.#editor.cursor);
    const promises = this instanceof PromiseInterface;
    let settled = false;
    const settle = (error: Error | null | undefined, result?: CompleterResult) => {
      if (settled || (promises && this.closed)) return;
      settled = true;
      // The callback API resumes before reporting completion errors. A
      // promise completer resumes after writing an error to the terminal.
      if (!error || !promises) this.resume();
      if (error) {
        const label = String(error);
        const stack = error.stack;
        const detail = !stack || stack.startsWith(label) ? stack || label : label + "\n" + stack;
        try { this.output?.write("Tab completion error: " + detail); }
        finally { if (promises && !this.closed) this.resume(); }
        return;
      }
      if (!result) return;
      const [hits, complete] = result;
      if (!hits?.length) return;
      if (!this.#applyCompletion(completionPrefix(hits), complete) && previousTab) {
        this.#editor.record();
        this.#writeCompletions(hits);
      }
    };
    const callback = (error: Error | null, result?: CompleterResult) => settle(error, result);
    let returned: void | CompleterResult | Promise<CompleterResult>;
    try {
      returned = promises || this.completer.length !== 2
        ? Reflect.apply(this.completer, promises ? this : undefined, [line])
        : this.completer(line, callback);
    } catch (error) {
      if (settled) throw error;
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
    if (Array.isArray(returned)) {
      if (promises) Promise.resolve(returned).then((result) => settle(null, result));
      else settle(null, returned);
    }
    // A callback-style completer may still be pending here.
  }
  #writeCompletions(hits: string[]) {
    const output = this.output;
    if (!output) return;
    const sizes = hits.map(columns);
    const step = 2 + sizes.reduce((max, width) => Math.max(max, width), 0);
    const width = this.columns;
    const perRow = Number.isFinite(width) ? Math.max(1, Math.floor(width / step)) : 1;
    let text = "\r\n";
    let count = 0;
    for (let i = 0; i < hits.length; ++i) {
      const hit = hits[i]!;
      if (!hit) {
        text += "\r\n\r\n";
        count = 0;
        continue;
      }
      if (count === perRow) {
        text += "\r\n";
        count = 0;
      }
      if (count) text += " ".repeat(step - sizes[i - 1]!);
      text += hit;
      count++;
    }
    if (count) text += "\r\n\r\n";
    output.write(text);
    this.#refreshLine();
  }
  getCursorPos() {
    return this.#position(this.line.slice(0, this.cursor));
  }
  #interrupt(key: "C" | "D") {
    const reject = this.#questionReject;
    releaseAll([() => this.close(), () => {
      reject?.(Object.assign(new Error("Aborted with Ctrl+" + key), {name:"AbortError", code:"ABORT_ERR"}));
    }]);
  }
  protected endInput() { if (!this.line) this.#interrupt("D"); }
  #onClose = () => this.close();
  close() {
    if (this.closed || this.#closing) return;
    this.#closing = true;
    let failure: {error: unknown} | undefined;
    try { this.pause(); }
    catch (error) { failure = {error}; }
    this.closed = true;
    const releases = this.#releases.splice(0).reverse();
    releases.push(() => this.emit("close"));
    releaseAll(releases, failure);
  }
  [Symbol.dispose]() { this.close(); }
  setPrompt(prompt: string) { this.#prompt = prompt; }
  getPrompt() { return this.#prompt; }
  clearLine() {
    if (this.output && this.terminal && this.cursor !== this.line.length) {
      const before = this.getCursorPos();
      this.cursor = this.line.length;
      const end = this.getCursorPos();
      if (before.rows !== end.rows) this.#refreshLine();
      else moveCursor(this.output, end.cols - before.cols, 0);
    }
    this.output?.write("\r\n");
    this.line = "";
    this.cursor = 0;
    this.#previousRows = 0;
  }
  prompt(preserveCursor = false) {
    if (this.paused) this.resume();
    if (!this.terminal || this.#dumb) {
      this.output?.write(this.#prompt);
      return;
    }
    if (!preserveCursor) this.#editor.cursor = 0;
    this.#refreshLine();
  }
  write(data: string | Buffer | null, key?: EditKey) {
    this.resume();
    if (this.terminal) {
      if (!key) {
        this.#lastWasTab = false;
        this.#editor.cancelYank();
      }
      if (key && this[editKey](key)) return;
      if (key?.name === "enter" || key?.name === "return") return this.#data(key.name === "enter" ? "\n" : "\r", true);
      this.#prefix = undefined;
    }
    if (data != null) this.#data(data, !!key);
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
  #cancelQuestion() {
    const request = this.#question;
    if (!request) return;
    this.#question = undefined;
    this.setPrompt(request.prompt);
    this.clearLine();
  }
  protected ask(prompt: string, options: QuestionOptions, answer?: Answer, reject?: (error: unknown) => void) {
    const signal = options?.signal;
    if (signal && (typeof signal !== "object" || !("aborted" in signal))) {
      throw Object.assign(new TypeError('The "options.signal" property must be an instance of AbortSignal. Received ' + received(signal)), {
        code: "ERR_INVALID_ARG_TYPE",
      });
    }
    if (signal?.aborted) { reject?.(abortError(signal)); return; }
    if (!answer && !signal) return;
    if (this.closed) {
      throw Object.assign(new Error("readline was closed"), {code: "ERR_USE_AFTER_CLOSE"});
    }

    // There is one displayed question. Each call owns its cancellation
    // listener, including a repeated prompt while the first is outstanding.
    let subscription: ReturnType<typeof watchQuestion> | undefined;
    const release = () => {
      if (this.#questionReject === cancel) this.#questionReject = undefined;
      subscription?.release();
    };
    const cancel = (error: Error) => releaseAll([release, () => reject?.(error)]);
    if (signal) {
      subscription = watchQuestion(signal, () => {
        // During registration this request does not own a displayed prompt.
        if (!subscription) return;
        if (this.#questionReject === cancel) this.#questionReject = undefined;
        this.#cancelQuestion();
      }, reject);
      if (!subscription.active) return;
    }
    let request: {prompt: string; answer: Answer} | undefined;
    const previous = this.#questionReject;
    try {
      if (reject) this.#questionReject = cancel;
      if (!this.#question) {
        request = {prompt: this.#prompt, answer: line => releaseAll([release, () => answer?.(line)])};
        this.#question = request;
        this.setPrompt(prompt);
      }
      if (!subscription || subscription.active) this.prompt();
    } catch (error) {
      if (this.#questionReject === cancel) this.#questionReject = previous;
      // A prompt writer may already have answered or installed another
      // question. Roll back only the request that failed to display.
      const restore = () => {
        if (!request || this.#question !== request) return;
        this.#question = undefined;
        this.setPrompt(request.prompt);
      };
      releaseAll([release, restore], {error});
    }
  }
}

const CallbackInterface = class Interface extends LineReader {
  question(prompt: string, options: QuestionOptions | Answer, callback?: Answer) {
    const answer = typeof options === "function" ? options : callback;
    const settings = options && typeof options === "object" ? options : {};
    this.ask(prompt, settings, typeof answer === "function" ? answer : undefined);
  }
};

const PromiseInterface = class Interface extends LineReader {
  question(prompt: string, options: QuestionOptions = {}) {
    return new Promise<string>((resolve, reject) => this.ask(prompt, options, resolve, reject));
  }
};
Object.defineProperty(CallbackInterface.prototype.question, promisify.custom, {
  value: function question(this: InstanceType<typeof CallbackInterface>, prompt: string, options?: QuestionOptions) {
    const settings = options && typeof options === "object" ? options : {};
    const signal = settings.signal;
    if (signal?.aborted) return Promise.reject(abortError(signal));
    return new Promise<string>((resolve, reject) => {
      const listener = signal ? watchQuestion(signal, () => {}, reject) : undefined;
      if (listener && !listener.active) return;
      const release = () => listener?.release();
      try {
        this.question(prompt, settings, line => releaseAll([release, () => resolve(line)]));
      } catch (error) {
        releaseAll([release], {error});
      }
    });
  },
  configurable: true, writable: true, enumerable: true,
});
export const Interface = new Proxy(CallbackInterface, {
  apply(target, _this, args: ConstructorParameters<typeof LineReader>) { return new target(...args); },
});
Object.defineProperty(Interface.prototype, "constructor", {value: Interface});

export function createInterface(...args: ConstructorParameters<typeof LineReader>) {
  return new Interface(...args);
}
export const promises = {
  Readline,
  Interface: PromiseInterface,
  createInterface: function(...args: ConstructorParameters<typeof LineReader>) {
    return new PromiseInterface(...args);
  },
};

// Preserve the public names when bundling with identifier minification.
for (const ctor of [Interface, PromiseInterface]) Object.defineProperty(ctor, "name", {value: "Interface"});
for (const factory of [createInterface, promises.createInterface]) Object.defineProperty(factory, "name", {value: "createInterface"});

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
type KeypressOptions = {escapeCodeTimeout?: number; isCompletionEnabled?: boolean};
export function emitKeypressEvents(stream: NodeJS.ReadableStream, options?: KeypressOptions) {
  installKeypress(stream, options);
}

function installKeypress(stream: NodeJS.ReadableStream, options?: KeypressOptions) {
  if (listening.has(stream)) return;
  const decoder = new StringDecoder("utf8");
  let pending = "";
  let timeout: NodeJS.Timeout | undefined;
  const {escapeCodeTimeout = 500} = options ?? {};
  const escape = "\x1b";
  function emit(sequence: string) {
    let meta = false;
    let ch = sequence;
    if (ch.startsWith(escape) && ch.length > 1) {
      meta = true;
      ch = ch.slice(1);
      if (ch.startsWith(escape) && ch.length > 1) ch = ch.slice(1);
    }
    if (meta && (ch.startsWith("O") || ch.startsWith("["))) {
      let code = ch;
      let modifier = 0;
      if (ch.startsWith("O")) {
        if (/^O\d/.test(ch)) {
          modifier = Number(ch[1]) - 1;
          code = "O" + ch.slice(2);
        }
      } else {
        const prefix = ch.startsWith("[[") ? "[[" : "[";
        const cmd = ch.slice(prefix.length);
        const numeric = /^(?:(\d\d?)(?:;(\d))?([~^$])|(\d{3}~))$/.exec(cmd);
        const letter = /^((\d;)?(\d))?([A-Za-z])$/.exec(cmd);
        if (numeric) {
          code = prefix + (numeric[4] ?? (numeric[1]! + numeric[3]!));
          modifier = Number(numeric[2] ?? 1) - 1;
        } else if (letter) {
          code = prefix + letter[4]!;
          modifier = Number(letter[3] ?? 1) - 1;
        }
      }
      const ctrl = !!(modifier & 4) || /^O[a-e]$/.test(code) || /^\[[235678]\^$/.test(code);
      const shift = !!(modifier & 1) || /^\[(?:[a-eZ]|[235678]\$)$/.test(code);
      const name = escapeKeys[code] ?? "undefined";
      stream.emit("keypress", undefined, {sequence, name, code, ctrl, meta: !!(modifier & 10), shift});
      return;
    }
    if (ch === escape) {
      stream.emit("keypress", undefined, {sequence, name: "escape", ctrl: false, meta: true, shift: false});
      return;
    }
    const ctrl = !meta && ch.charCodeAt(0) <= 0x1a && !keys[ch];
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
    if (!stream.listenerCount("keypress")) {
      stream.removeListener("data",read);
      stream.on("newListener",attach);
      return;
    }
    // Tabs within pasted text are literal. Only the final code point of
    // this input event can invoke the application's completer.
    const text = typeof data === "string" ? data : decoder.write(Buffer.from(data));
    if (!text) return;
    clearTimeout(timeout);
    let offset = 0;
    for (const char of text) {
      offset += char.length;
      if (offset === char.length && options instanceof LineReader) {
        options._sawKeyPress = char.length === text.length;
      }
      if (options) options.isCompletionEnabled = offset === text.length;
      pending += char;
      if (pending === escape || pending === escape + escape || /^\x1b{1,2}(?:O\d?|\[\[?\d{0,3}(?:;\d?)?)$/.test(pending)) continue;
      flush();
    }
    if (text.endsWith(escape)) timeout = setTimeout(flush, escapeCodeTimeout);
  }
  function attach(event: string | symbol) {
    if (event !== "keypress") return;
    stream.removeListener("newListener",attach);
    stream.on("data",read);
  }
  function undo(failure?: {error: unknown}) {
    listening.delete(stream);
    pending = "";
    releaseAll([
      () => clearTimeout(timeout),
      () => stream.removeListener("data", read),
      () => stream.removeListener("newListener", attach),
    ], failure);
  }
  listening.add(stream);
  try {
    if (stream.listenerCount("keypress")) attach("keypress");
    else stream.on("newListener", attach);
  } catch (error) {
    undo({error});
  }
  // Only a constructor that installed this decoder may roll it back. A
  // concurrent keypress consumer keeps using the decoder after a failure.
  return () => {
    options = undefined;
    if (!stream.listenerCount("keypress")) undo();
  };
}
