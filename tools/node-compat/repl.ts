// Spec: docs/specs/node-compat.md
import {EventEmitter} from "node:events";
import {inspect} from "node:util";
import {Console} from "./console.ts";
import {Interface, type EditKey} from "./readline.ts";
import {LineHistory} from "./readline-history.ts";
import {ReplHistoryFile} from "./repl-history-file.ts";
import {commandErrored, completionPrefix, continueLine, editKey, submittedCursor} from "./readline-editor.ts";

declare const __CAVETTO_WEB__: boolean;
declare const __cavettoNodeSyntax: (source: string) => boolean;
const parses = __CAVETTO_WEB__ ? undefined : __cavettoNodeSyntax;
if (!__CAVETTO_WEB__) Reflect.deleteProperty(globalThis, "__cavettoNodeSyntax");

function unsupported(message: string) {
  return Object.assign(new Error(message), {code: "ENOTSUP"});
}

// The native parser drops its stencil immediately. No evaluation or access
// to the REPL's context is needed, even for anonymous function expressions.
export function isValidSyntax(input: unknown) {
  if (!parses) throw unsupported("REPL syntax checks require the native parser");
  let source: string;
  try { source = String(input); } catch { return false; }
  if (parses(source) || parses("_=" + source)) return true;
  // A classic script cannot parse top-level await. Use an async function
  // body only for await forms, keeping top-level returns invalid.
  return /\bawait\b/.test(source) && !/\breturn\b/.test(source) &&
    parses("async () => {\n" + source + "\n}");
}

type Completion = (error: Error | null, result?: [string[],string]) => void;
export const REPL_MODE_SLOPPY = Symbol("repl-sloppy");
export const REPL_MODE_STRICT = Symbol("repl-strict");
export const writer = (value: unknown) => inspect(value);
export class Recoverable extends SyntaxError {
  constructor(readonly err: Error) { super(err.message); }
}

type HistoryCallback<T> = (error: Error | null, server: T) => void;
type HistoryOptions<T> = {
  filePath?: string;
  size?: number;
  history?: string[];
  removeHistoryDuplicates?: boolean;
  onHistoryFileLoaded?: HistoryCallback<T>;
};
type Context = Record<string, unknown>;
type Action = (this: REPLServer, args: string) => void;
type Command = {help?: string; action: Action};
type Evaluate = (this: REPLServer, code: string, context: Context, filename: string,
  callback: (error: Error | null, result?: unknown) => void) => void;
type Options = {
  prompt?: string; input?: NodeJS.ReadableStream; output?: NodeJS.WritableStream;
  terminal?: boolean; eval?: Evaluate; writer?: typeof writer; ignoreUndefined?: boolean;
  useGlobal?: boolean; useColors?: boolean; replMode?: symbol; historySize?: number;
  breakEvalOnSigint?: boolean;
  completer?: (line: string, callback: Completion) => void | [string[], string];
};

// Follow inherited data properties without reading an accessor or skipping
// an own accessor that masks a prototype member.
function member(object: unknown, name: string): unknown {
  const seen = new Set<unknown>();
  while (object != null && !seen.has(object)) {
    seen.add(object);
    const descriptor = Object.getOwnPropertyDescriptor(object, name);
    if (descriptor) return Object.hasOwn(descriptor, "value") ? descriptor.value : undefined;
    object = Object.getPrototypeOf(object);
  }
}

// Session source is independent of the bounded, deduplicated history
// used by readline. The public lines array is reset with the local context.
function sessionLines() {
  return Object.assign([] as string[], {level: [] as {line: number; depth: number}[]});
}

export class REPLServer extends Interface {
  readonly _domain = new EventEmitter();
  readonly commands: Record<string, Command> = Object.create(null);
  readonly useGlobal: boolean;
  readonly useColors: boolean;
  readonly ignoreUndefined: boolean;
  readonly replMode: symbol;
  readonly eval: Evaluate;
  readonly writer: typeof writer;
  context: Context;
  editorMode = false;
  lines = sessionLines();
  #buffer = "";
  #submitted = false;
  #loading = false;
  #initialPrompt = this.getPrompt();
  #sequence = 0;
  #historyFile: ReplHistoryFile | undefined;
  #historyPaused = false;
  #closing = false;
  last: unknown = undefined;
  underscoreAssigned = false;
  lastError: unknown = undefined;
  underscoreErrAssigned = false;

  constructor(options: Options | string = {}) {
    const opts = typeof options === "string" ? {prompt: options} : options;
    const evaluate = opts.eval;
    if (evaluate && opts.breakEvalOnSigint) {
      throw Object.assign(new TypeError("Cannot specify both 'breakEvalOnSigint' and 'eval'"),
        {code:"ERR_INVALID_REPL_EVAL_CONFIG"});
    }
    if (__CAVETTO_WEB__ && typeof evaluate !== "function") {
      throw unsupported("Web REPL requires an application evaluator");
    }
    // Reject a missing endpoint before readline attaches listeners. Web
    // applications supply both streams, even if they set fields on process.
    const input = opts.input ?? (__CAVETTO_WEB__ ? undefined : process.stdin);
    const output = opts.output ?? (__CAVETTO_WEB__ ? undefined : process.stdout);
    if (!input || !output || (__CAVETTO_WEB__ && (
      typeof input.on !== "function" || typeof input.removeListener !== "function" ||
      typeof input.resume !== "function" || typeof input.pause !== "function" ||
      typeof output.write !== "function"
    ))) {
      throw Object.assign(new TypeError("REPL requires readable input and writable output"),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    const tty = "isTTY" in output && !!output.isTTY;
    const complete = opts.completer;
    super({input, output, terminal: opts.terminal ?? tty, prompt: opts.prompt ?? "> ",
      completer: typeof complete === "function" && complete.length !== 2
        ? (line, callback) => callback(null, Reflect.apply(complete, undefined, [line]))
        : complete ?? ((line, callback) =>
          this.#complete(line, this.editorMode ? this.completeOnEditorMode(callback) : callback))
    });
    this.useGlobal = opts.useGlobal ?? false;
    this.useColors = opts.useColors ?? (this.terminal && tty);
    this.ignoreUndefined = opts.ignoreUndefined ?? false;
    this.replMode = opts.replMode ?? REPL_MODE_SLOPPY;
    this.historySize = opts.historySize ?? 30;
    this.context = this.#prepareContext();
    this.writer = opts.writer ?? (value => inspect(value, {colors:this.useColors}));
    this.eval = evaluate ?? ((_code, _ctx, _filename, done) =>
      done(unsupported("This runtime requires a custom REPL evaluator")));
    this.defineCommand("break", {help:"Sometimes you get stuck, this gets you out", action(){
      this.clearBufferedCommand(); this.displayPrompt();
    }});
    this.defineCommand("clear", {help:this.useGlobal ? "Alias for .break" : "Break, and also clear the local context", action(){
      this.clearBufferedCommand();
      if (!this.useGlobal) {
        this.output?.write("Clearing context...\n");
        this.resetContext();
      }
      this.displayPrompt();
    }});
    if (this.terminal) this.defineCommand("editor", {help:"Enter editor mode", action(){
      this.#editor(true);
      this.output?.write("// Entering editor mode (Ctrl+D to finish, Ctrl+C to cancel)\n");
    }});
    let interrupted = false;
    this.on("SIGINT", () => {
      const empty = !this.line && !this.#buffer;
      this.clearLine();
      this.#editor(false);
      if (empty && interrupted) return this.close();
      if (empty) this.output?.write("(To exit, press Ctrl+C again or Ctrl+D or type .exit)\n");
      interrupted = empty;
      this.lines.level = [];
      this.clearBufferedCommand();
      this.displayPrompt();
    });
    this.defineCommand("exit", {help:"Exit the REPL", action(){this.close();}});
    this.defineCommand("help", {help:"Print this help message", action(){
      const names = Object.keys(this.commands).sort();
      const width = Math.max(...names.map(name=>name.length)) + 3;
      for (const name of names) {
        const help = this.commands[name]?.help;
        this.output?.write("." + (help ? name.padEnd(width) + help : name) + "\n");
      }
      this.output?.write("\nPress Ctrl+C to abort current expression, Ctrl+D to exit the REPL\n");
      this.displayPrompt();
    }});
    this.once("close", () => this.emit("exit"));
    if (!__CAVETTO_WEB__) {
      this.defineCommand("save", {help:"Save all evaluated commands in this REPL session to a file", action(path){
        if (!path) {
          this.output?.write('The "file" argument must be specified\n');
        } else {
          try {
            process.getBuiltinModule("fs").writeFileSync(path, this.lines.join("\n"));
            this.output?.write("Session saved to: " + path + "\n");
          } catch {
            this.output?.write("Failed to save: " + path + "\n");
          }
        }
        this.displayPrompt();
      }});
      this.defineCommand("load", {help:"Load JS from a file into the REPL session", action(path){
        if (!path) {
          this.output?.write('The "file" argument must be specified\n');
        } else {
          try {
            const fs = process.getBuiltinModule("fs");
            if (!fs.statSync(path).isFile()) {
              this.output?.write("Failed to load: " + path + " is not a valid file\n");
            } else {
              // Read through the bounded app provider before switching mode.
              // Feed the same line, history and evaluator path as typed edits.
              const contents = fs.readFileSync(path,"utf8");
              this.#editor(true);
              this.#loading = true;
              try { this.write(contents); }
              finally {
                this.#loading = false;
                this.#editor(false);
              }
              if (!this.#closing && !this.closed) this.write("\n");
            }
          } catch {
            this.output?.write("Failed to load: " + path + "\n");
          }
        }
        if (!this.#closing && !this.closed) this.displayPrompt();
      }});
      this.on("history", () => this.#historyFile?.changed(this.history));
    }
    this.on("line", (line:string) => {
      if (this.#closing || this.closed) return;
      interrupted = false;
      const submitted = this.#submitted;
      this.#submitted = false;
      if (!this.terminal && this.historySize > 0 && line.trim() && line !== this.history[0]) {
        if (this.removeHistoryDuplicates) {
          const duplicate = this.history.indexOf(line);
          if (duplicate >= 0) this.history.splice(duplicate, 1);
        }
        this.history.unshift(line);
        if (this.history.length > this.historySize) this.history.pop();
        this.emit("history", this.history);
      }
      if (this.editorMode) {
        this.#buffer += line + "\n";
        // Only a separately typed Enter continues indentation. A paste or
        // a loaded file already includes its own leading whitespace.
        const prefix = this._sawKeyPress && !this.#loading ? /^\s+/.exec(line)?.[0] : undefined;
        if (prefix) this.write(prefix);
        this.#remember(line);
        return;
      }
      const text = line.trim();
      if (!text.startsWith(".") || text.startsWith("..") || !Number.isNaN(Number.parseFloat(text))) {
        return this.#evaluate(line, submitted);
      }
      const cmd = /^\.([^\s]+)\s*(.*)$/.exec(text);
      const command = cmd && this.commands[cmd[1]!];
      if (command) command.action.call(this, cmd[2]!);
      else if (this.#buffer) return this.#evaluate(line, submitted);
      else {
        this.output?.write("Invalid REPL keyword\n");
        this[commandErrored] = false;
        this.#remember(line);
        this.displayPrompt();
      }
    });
    this.displayPrompt();
  }

  #remember(line: string) {
    if (!line) this.lines.level = [];
    this.lines.push(line);
  }

  #evaluate(line: string, submitted = false) {
    const code = this.#buffer + line + "\n";
    const cursor = this[submittedCursor] ?? line.length;
    const session = this.lines;
    const finish = (error: Error | null, ...values: unknown[]) => {
      if (this.lines !== session) return;
      this.#remember(line);
      if (error instanceof Recoverable && !submitted && this.terminal && !this.closed) {
        this[continueLine](line.replaceAll("\r", "\n"), cursor);
        return;
      }
      this.clearBufferedCommand();
      if (!error) this[commandErrored] = false;
      if (error instanceof Recoverable && !submitted) this.#buffer = code;
      else if (error) {
        this[commandErrored] = true;
        this.lines.level = [];
        if (error instanceof Recoverable) error = error.err;
        if (!this.underscoreErrAssigned) this.lastError = error;
        this.output?.write("Uncaught " + error + "\n");
      } else if (values.length === 1 && !(this.ignoreUndefined && values[0] === undefined)) {
        if (!this.underscoreAssigned) this.last = values[0];
        this.output?.write(this.writer(values[0]) + "\n");
      }
      if (!this.#closing && !this.closed) this.displayPrompt();
    };
    let callbackStarted = false;
    try {
      this.eval(code, this.context, "REPL" + ++this.#sequence, (error, ...values) => {
        callbackStarted = true;
        finish(error, ...values);
      });
    } catch (error) {
      if (callbackStarted) throw error;
      if (this.lines !== session) return;
      this.clearBufferedCommand();
      if (!this.underscoreErrAssigned) this.lastError = error;
      this.output?.write("Uncaught " + this.writer(error) + "\n");
      if (!this.#closing && !this.closed) this.displayPrompt();
    }
  }

  setupHistory(config: string | HistoryOptions<this> = {}, callback?: HistoryCallback<this>) {
    const options: HistoryOptions<this> = typeof config === "string" ? {filePath: config} : config;
    const ready = typeof callback === "function" ? callback : options.onHistoryFileLoaded;
    const {history, size, removeHistoryDuplicates} = options;
    const next = new LineHistory({
      ...(history === undefined ? {} : {history}),
      historySize: size === undefined ? this.historySize : size,
      removeHistoryDuplicates: removeHistoryDuplicates ?? false,
    });
    // Read the path before replacing the current manager. A throwing getter
    // must leave its history, file and input pause state intact.
    const filePath = options.filePath;
    const path = typeof filePath === "string" ? filePath.trim() : filePath;
    if (ready != null && typeof ready !== "function") {
      throw Object.assign(new TypeError("History callback must be a function"), {code:"ERR_INVALID_ARG_TYPE"});
    }
    this.#stopHistory();
    this.history = next.history;
    this.historyIndex = next.historyIndex;
    this.historySize = next.historySize;
    this.removeHistoryDuplicates = next.removeHistoryDuplicates;
    if (!ready) return this.#resumeHistory();
    // An empty path explicitly disables file history on both platforms.
    // Web still supports the in-memory manager, but cannot persist a file.
    if (__CAVETTO_WEB__ && path !== "") {
      this.#resumeHistory();
      return process.nextTick(ready, unsupported("Web REPL has no file history"), this);
    }
    if (path === "" || this.closed || this.#closing) {
      this.#resumeHistory();
      return ready(null, this);
    }
    let initializing = true;
    const file = new ReplHistoryFile(failed => {
      if (this.#historyFile !== file || this.closed) return;
      if (failed) {
        const message = initializing ? "Could not open history file." : "Could not update history file.";
        this.output?.write("\nError: " + message + "\nREPL session history will not be persisted.\n");
      } else {
        this.emit("flushHistory");
      }
      if (this.#historyFile !== file || this.closed) return;
      if (failed) this.#historyFile = undefined;
      if (initializing) {
        initializing = false;
        this.#resumeHistory();
        ready(null, this);
      }
    });
    this.#historyFile = file;
    void file.open(path, this);
    if (!this.paused) {
      this.#historyPaused = true;
      this.pause();
    }
  }
  #resumeHistory() {
    if (!this.#historyPaused) return;
    this.#historyPaused = false;
    if (!this.closed) this.resume();
  }
  #stopHistory() {
    const file = this.#historyFile;
    this.#historyFile = undefined;
    file?.close();
  }
  override close() {
    if (this.closed || this.#closing) return;
    this.#closing = true;
    this.#historyPaused = false;
    const file = this.#historyFile;
    if (this.terminal && file?.isFlushing) {
      this.#historyFile = undefined;
      file.close(failed => {
        try {
          if (!failed) this.emit("flushHistory");
        } finally {
          super.close();
        }
      });
      return;
    }
    this.#stopHistory();
    try {
      process.nextTick(() => super.close());
    } catch (error) {
      this.#closing = false;
      throw error;
    }
  }
  clearBufferedCommand() { this.#buffer = ""; }
  createContext(): Context {
    if (this.useGlobal) return globalThis;
    const context: Context = {};
    // Preserve the application's enumerable bindings without executing its
    // getters during startup or reset. Private host bindings stay private.
    for (const name of Object.keys(globalThis)) {
      if (name.startsWith("__cavetto") || name === "global" || name === "globalThis" ||
          name === "console" || name === "_" || name === "_error") continue;
      const descriptor = Object.getOwnPropertyDescriptor(globalThis, name);
      if (descriptor) Object.defineProperty(context, name, descriptor);
    }
    Object.defineProperties(context, {
      global: {value: context, enumerable: true, configurable: true, writable: true},
      globalThis: {value: context, configurable: true, writable: true},
      console: {value: new Console({stdout: this.output!}), configurable: true, writable: true}
    });
    return context;
  }
  #prepareContext(): Context {
    const context = this.createContext();
    this.underscoreAssigned = this.underscoreErrAssigned = false;
    for (const [name, result, assigned] of [
      ["_", "last", "underscoreAssigned"], ["_error", "lastError", "underscoreErrAssigned"]
    ] as const) {
      Object.defineProperty(context, name, {
        configurable: true,
        get: () => this[result],
        set: (value: unknown) => {
          this[result] = value;
          if (this[assigned]) return;
          this[assigned] = true;
          this.output?.write("Expression assignment to " + name + " now disabled.\n");
        }
      });
    }
    return context;
  }
  resetContext() {
    this.context = this.#prepareContext();
    this.lines = sessionLines();
    this.emit("reset", this.context);
    return this.context;
  }
  override setPrompt(prompt: string) {
    this.#initialPrompt = prompt;
    super.setPrompt(prompt);
  }
  displayPrompt(preserveCursor = false) {
    super.setPrompt(this.#buffer ? "| " : this.#initialPrompt);
    this.prompt(preserveCursor);
  }
  #editor(enabled: boolean) {
    this.editorMode = enabled;
    super.setPrompt(enabled ? "" : this.#initialPrompt);
  }
  protected override [editKey](key: EditKey): boolean {
    if (this.editorMode) {
      if (key.ctrl && !key.shift) {
        if (key.name === "d") { this.endInput(); return true; }
        if (key.name === "n" || key.name === "p") return true;
      } else if (key.name === "up" || key.name === "down") return true;
    }
    return super[editKey](key, !this.editorMode);
  }
  protected override endInput() {
    if (!this.editorMode) {
      if (!this.line) this.clearLine();
      return super.endInput();
    }
    this.#editor(false);
    // Let readline submit the final editable line through history and the
    // ordinary line handler. A recoverable error now ends this edit.
    this.#submitted = true;
    try { super.write(null, {name: "return"}); }
    finally { this.#submitted = false; }
  }
  completeOnEditorMode(callback: Completion): Completion {
    return (error,result) => {
      if (error || !result) return callback(error);
      const [items, token = ""] = result;
      const matches = items.filter(Boolean);
      if (!token || !matches.length) return callback(null,[matches,token]);
      callback(null, [[completionPrefix(matches)], token]);
    };
  }
  complete(line: string, callback: Completion) {
    this.completer?.(line, callback);
  }
  #complete(line: string, callback: Completion) {
    const token = /[.\w$]*$/.exec(line)?.[0] ?? "";
    const keys = new Set<string>();
    if (token.startsWith(".")) {
      for (const name of Object.keys(this.commands)) keys.add("." + name);
    } else {
      const parts = token.split(".");
      parts.pop();
      const prefix = parts.length ? parts.join(".") + "." : "";
      let target: unknown = this.context;
      for (const part of parts) {
        // Never invoke accessors during tab completion.
        if (target == null) break;
        target = member(target, part);
      }
      if (!prefix) for (const name of Object.getOwnPropertyNames(globalThis)) {
        if (!name.startsWith("__cavetto")) keys.add(name);
      }
      const seen = new Set<unknown>();
      while (target != null && !seen.has(target)) {
        seen.add(target);
        for (const name of Object.getOwnPropertyNames(target)) {
          if (target !== globalThis || !name.startsWith("__cavetto")) keys.add(prefix + name);
        }
        target = Object.getPrototypeOf(target);
      }
    }
    callback(null, [[...keys].filter(key=>key.startsWith(token)).sort(),token]);
  }
  defineCommand(keyword: string, cmd: Command | Action) {
    const command = typeof cmd === "function" ? {action:cmd} : cmd;
    if (typeof command?.action !== "function") {
      throw Object.assign(new TypeError("Expected command action to be a function"), {code:"ERR_INVALID_ARG_TYPE"});
    }
    this.commands[keyword] = command;
  }
}
export function start(options?: Options | string) { return new REPLServer(options); }
