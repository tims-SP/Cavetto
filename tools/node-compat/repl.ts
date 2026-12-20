// Spec: docs/specs/node-compat.md
import {EventEmitter} from "node:events";
import {inspect} from "node:util";
import {Interface} from "./readline.ts";

export const REPL_MODE_SLOPPY = Symbol("repl-sloppy");
export const REPL_MODE_STRICT = Symbol("repl-strict");
export const writer = (value: unknown) => inspect(value);
export class Recoverable extends SyntaxError {
  constructor(readonly err: Error) { super(err.message); }
}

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
};

export class REPLServer extends Interface {
  readonly _domain = new EventEmitter();
  readonly commands: Record<string, Command> = Object.create(null);
  readonly history: string[] = [];
  readonly historySize: number;
  readonly useGlobal: boolean;
  readonly useColors: boolean;
  readonly ignoreUndefined: boolean;
  readonly replMode: symbol;
  readonly eval: Evaluate;
  readonly writer: typeof writer;
  context: Context;
  #buffer = "";
  #sequence = 0;
  #historyPath?: string;

  constructor(options: Options | string = {}) {
    const opts = typeof options === "string" ? {prompt: options} : options;
    if (opts.eval && opts.breakEvalOnSigint) {
      throw Object.assign(new TypeError("Cannot specify both 'breakEvalOnSigint' and 'eval'"),
        {code:"ERR_INVALID_REPL_EVAL_CONFIG"});
    }
    const output = opts.output ?? process.stdout;
    const tty = "isTTY" in output && !!output.isTTY;
    super({input: opts.input ?? process.stdin, output, terminal: opts.terminal ?? tty, prompt:opts.prompt ?? "> "});
    this.useGlobal = opts.useGlobal ?? false;
    this.useColors = opts.useColors ?? (this.terminal && tty);
    this.ignoreUndefined = opts.ignoreUndefined ?? false;
    this.replMode = opts.replMode ?? REPL_MODE_SLOPPY;
    this.historySize = opts.historySize ?? 30;
    this.context = this.createContext();
    this.writer = opts.writer ?? (value => inspect(value, {colors:this.useColors}));
    this.eval = opts.eval ?? ((_code, _ctx, _filename, done) => done(Object.assign(
      new Error("This runtime requires a custom REPL evaluator"), {code:"ENOTSUP"})));
    this.defineCommand("break", {help:"Sometimes you get stuck, this gets you out", action(){
      this.clearBufferedCommand(); this.displayPrompt();
    }});
    this.defineCommand("clear", {help:"Break, and also clear the local context", action(){
      this.clearBufferedCommand();
      if (!this.useGlobal) this.resetContext();
      this.displayPrompt();
    }});
    this.defineCommand("exit", {help:"Exit the REPL", action(){this.close();}});
    this.defineCommand("help", {help:"Print this help message", action(){
      const names = Object.keys(this.commands).sort();
      const width = Math.max(...names.map(name=>name.length)) + 4;
      for (const name of names) {
        const help = this.commands[name]?.help;
        this.output?.write("." + (help ? name.padEnd(width) + help : name) + "\n");
      }
      this.output?.write("\nPress Ctrl+C to abort current expression, Ctrl+D to exit the REPL\n");
      this.displayPrompt();
    }});
    this.defineCommand("save", {help:"Save all evaluated commands in this REPL session to a file", action(path){
      const fs = process.getBuiltinModule("fs");
      fs.writeFileSync(path, this.history.slice(1).reverse().join("\n") + "\n");
      this.displayPrompt();
    }});
    this.defineCommand("load", {help:"Load JS from a file into the REPL session", action(path){
      const contents = process.getBuiltinModule("fs").readFileSync(path,"utf8");
      this.#evaluate(contents.replace(/\n$/, ""));
    }});
    this.once("close", () => this.emit("exit"));
    this.on("line", (line:string) => {
      if (this.historySize > 0 && line.trim() && line !== this.history[0]) {
        this.history.unshift(line);
        if (this.history.length > this.historySize) this.history.pop();
        this.emit("history", this.history);
        if (this.#historyPath) process.getBuiltinModule("fs").writeFileSync(this.#historyPath,this.history.join("\n"));
      }
      const cmd = /^\s*\.([^\s\d]\S*)\s*(.*)$/.exec(line);
      if (!cmd) return this.#evaluate(line);
      const command = this.commands[cmd[1]!];
      if (command) command.action.call(this, cmd[2]!.trim());
      else { this.output?.write("Invalid REPL keyword\n"); this.displayPrompt(); }
    });
    this.displayPrompt();
  }

  #evaluate(line: string) {
    const code = this.#buffer + line + "\n";
    const finish = (error: Error | null, ...values: unknown[]) => {
      this.clearBufferedCommand();
      if (error instanceof Recoverable) this.#buffer = code;
      else if (error) {
        this.context._error = error;
        this.output?.write("Uncaught " + error + "\n");
      } else if (values.length && !(this.ignoreUndefined && values[0] === undefined)) {
        this.context._ = values[0];
        this.output?.write(this.writer(values[0]) + "\n");
      }
      this.displayPrompt();
    };
    this.eval(code, this.context, "REPL" + ++this.#sequence, finish);
  }

  setupHistory(path: string, callback: (error: Error | null, server: this) => void) {
    process.nextTick(() => {
      const fs = process.getBuiltinModule("fs");
      try {
        if (!fs.existsSync(path)) fs.writeFileSync(path,"");
        const previous = fs.readFileSync(path,"utf8").split(/\r?\n/).filter(Boolean);
        this.history.push(...previous.slice(0, Math.max(0,this.historySize-this.history.length)));
        this.#historyPath = path;
      } catch (error) { callback(error as Error, this); return; }
      callback(null, this);
    });
  }
  clearBufferedCommand() { this.#buffer = ""; }
  createContext(): Context { return this.useGlobal ? globalThis : {...globalThis}; }
  resetContext() {
    this.context = this.createContext();
    this.emit("reset", this.context);
    return this.context;
  }
  displayPrompt() {
    if (this.#buffer) this.output?.write("... ");
    else this.prompt();
  }
  complete(line:string, callback: (error: null, result:[string[],string])=>void) {
    const token = /[.\w$]*$/.exec(line)?.[0] ?? "";
    const keys = token.startsWith(".") ? Object.keys(this.commands).map(name=>"."+name) : Object.keys(this.context);
    callback(null, [keys.filter(key=>key.startsWith(token)).sort(),token]);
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
