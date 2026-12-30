// Spec: docs/specs/node-compat.md. A connection lives only in this application's generation.
import { Buffer } from "buffer";
import { channel } from "./diagnostics.ts";
import { taskSync } from "./bridge.cjs";

export const constants = require("./linux-constants.json").sqlite as typeof import("node:sqlite").constants;
type Options = {open?: boolean, readOnly?: boolean, enableForeignKeyConstraints?: boolean,
  enableDoubleQuotedStringLiterals?: boolean, defensive?: boolean, readBigInts?: boolean,
  returnArrays?: boolean, allowBareNamedParameters?: boolean, allowUnknownNamedParameters?: boolean,
  timeout?: number, allowExtension?: boolean, limits?: Record<string, number>};
type Parameter = string | number | bigint | boolean | null | ArrayBufferLike | ArrayBufferView;
type Arguments = (Parameter | Record<string, Parameter>)[];
type Encoded = string | number | null | { real: string } | { int: string } | { blob: string };
type Rows = {names: string[], rows: Encoded[][]};
type Execute = (method: string, source: string | number, bindings?: Encoded[]) => unknown;
type CursorState = {id: number, cursor: number | undefined};
type CursorStart = {cursor: number, names: string[], row: Encoded[] | null};
// All connections in this instance share the synchronous callback channel.
// A callback can issue nested queries, but cannot resume another live cursor.
let callbackDepth = 0;
type Profile = {sql: string, start: number};
let profiling: DatabaseSync | undefined;
// Mirror the existing owner-thread callback dispatch rules for a profile
// published locally after a prepared statement returns.
const profileQueries = new Set(["sqlite.prepare","sqlite.run","sqlite.get","sqlite.all",
  "sqlite.columns","sqlite.expanded","sqlite.exec"]);
const queries = channel("sqlite.db.query");
const taggedStatements = new WeakSet<StatementSync>();
const construct = Symbol("database.prepare");

function invalid(message: string, code = "ERR_INVALID_ARG_TYPE") {
  const ErrorClass = code === "ERR_OUT_OF_RANGE" ? RangeError :
    code.startsWith("ERR_INVALID_ARG") ? TypeError : Error;
  return Object.assign(new ErrorClass(message), { code });
}

function check(value: unknown, name: string, type: string) {
  if (value === null || typeof value !== type) {
    throw invalid('The "' + name + '" argument must be ' + (type === "object" ? "an " : "a ") + type + ".");
  }
}
function checkOptions(options: object, types: Record<string, string>) {
  check(options, "options", "object");
  for (const [key, type] of Object.entries(types)) {
    if (key in options) check(Reflect.get(options, key), "options." + key, type);
  }
}

function rawBuffer(value: unknown): value is ArrayBufferLike {
  return value instanceof ArrayBuffer || (typeof SharedArrayBuffer !== "undefined" && value instanceof SharedArrayBuffer);
}

function encode(value: Parameter, index: number): Encoded {
  if (typeof value === "boolean") return {int: value ? "1" : "0"};
  if (rawBuffer(value)) return {blob: Buffer.from(new Uint8Array(value)).toString("base64")};
  if (value === null || typeof value === "string") return value;
  if (typeof value === "bigint") {
    if (BigInt.asIntN(64, value) !== value) throw invalid("BigInt value is too large to bind", "ERR_INVALID_ARG_VALUE");
    return {int: String(value)};
  }
  if (typeof value === "number") return Number.isNaN(value) ? null : Number.isFinite(value) ? value : {real:String(value)};
  if (ArrayBuffer.isView(value)) {
    return {blob: Buffer.from(value.buffer, value.byteOffset, value.byteLength).toString("base64")};
  }
  throw invalid("Provided value cannot be bound to SQLite parameter " + index);
}

function integer(value: string, large: boolean) {
  if (large) return BigInt(value);
  if (!Number.isSafeInteger(Number(value))) throw invalid("Value is too large to be represented as a JavaScript number: " + value, "ERR_OUT_OF_RANGE");
  return Number(value);
}

function decode(value: Encoded, large: boolean) {
  if (!value || typeof value !== "object") return value;
  if ("real" in value) return Number(value.real);
  if ("blob" in value) return new Uint8Array(Buffer.from(value.blob, "base64"));
  return integer(value.int, large);
}

type Callback = (...values: unknown[]) => unknown;
type ChangesetCallbacks = {
  filter: ((table: string) => boolean) | undefined;
  onConflict: ((kind: number) => number) | undefined;
};
type FunctionOptions = {
  useBigIntArguments?: boolean, deterministic?: boolean, directOnly?: boolean, varargs?: boolean,
  start?: unknown, step?: Callback, inverse?: Callback, result?: Callback
};
type Registration = {request: unknown[], fn: Callback | undefined, options: FunctionOptions, name: string, arity: number};
type Invocation = [phase:string, id:number, group:number, args:Encoded[]];
function readFunctionOptions(options: FunctionOptions, aggregate: boolean): FunctionOptions {
  check(options, "options", "object");
  const snapshot: FunctionOptions = Object.create(null);
  if (aggregate) {
    const start = options.start;
    if (start === undefined) {
      throw invalid('The "options.start" argument must be a function or a primitive value.');
    }
    snapshot.start = start;
    const step = options.step;
    check(step, "options.step", "function");
    if (step !== undefined) snapshot.step = step;
    const result = options.result;
    if (typeof result === "function") snapshot.result = result;
  }
  for (const key of ["useBigIntArguments", "varargs", "deterministic", "directOnly"] as const) {
    if (aggregate && key === "deterministic") continue;
    const value = options[key];
    if (value === undefined) continue;
    check(value, "options." + key, "boolean");
    snapshot[key] = value;
  }
  if (aggregate) {
    const inverse = options.inverse;
    if (inverse !== undefined) {
      check(inverse, "options.inverse", "function");
      snapshot.inverse = inverse;
    }
  }
  return snapshot;
}

function returned(value: unknown) {
  if (value === undefined || value === null) return null;
  if (typeof value === "bigint" && BigInt.asIntN(64,value)!==value) throw invalid("BigInt value is too large for SQLite", "ERR_SQLITE_ERROR");
  if (value instanceof Promise) throw invalid("Asynchronous user-defined functions are not supported", "ERR_SQLITE_ERROR");
  if (typeof value === "number" || typeof value === "bigint" || typeof value === "string" || ArrayBuffer.isView(value)) {
    return encode(value, 1);
  }
  throw invalid("Returned JavaScript value cannot be converted to a SQLite value", "ERR_SQLITE_ERROR");
}

export class StatementSync {
  readonly #sql: string;
  readonly #execute: Execute;
  readonly #names: (string | null)[];
  #closed = false;
  #busy = false;
  #revision = 0;
  readonly #access: (live?: boolean) => void;
  #last: Encoded[];
  #large = false;
  #arrays = false;
  #bare = true;
  #unknown = false;

  readonly #valid: () => boolean;
  readonly #databaseId: number;
  readonly #cursors: FinalizationRegistry<CursorState>;
  #cursor: CursorState | undefined;
  constructor(token: symbol, sql: string, execute: Execute, options: Options, readonlyValid: () => boolean, access: (live?: boolean) => void,
    databaseId: number, cursors: FinalizationRegistry<CursorState>) {
    if (token !== construct) throw invalid("Illegal constructor", "ERR_ILLEGAL_CONSTRUCTOR");
    this.#sql = sql;
    this.#valid = readonlyValid;
    this.#access = access;
    this.#databaseId = databaseId;
    this.#cursors = cursors;
    this.#execute = (method, source, bindings) => {
      this.#check();
      this.#busy = true;
      try {
        const result = execute(method, source, bindings);
        if (bindings) this.#last = bindings;
        return result;
      } finally { this.#busy = false; }
    };
    this.#large = options.readBigInts ?? false;
    this.#arrays = options.returnArrays ?? false;
    this.#bare = options.allowBareNamedParameters ?? true;
    this.#unknown = options.allowUnknownNamedParameters ?? false;
    this.#names = execute("prepare", sql) as (string | null)[];
    this.#last = this.#names.map(() => null);
  }

  #check() {
    if (this.#busy) throw invalid("statement is already being executed", "ERR_INVALID_STATE");
    if (this.#closed || !this.#valid()) throw invalid("statement has been finalized", "ERR_INVALID_STATE");
  }
  get sourceSQL() { this.#check(); return this.#sql; }
  get expandedSQL() { return this.#execute("expanded", this.#sql, this.#last) as string; }
  columns() {
    const cols = this.#execute("columns", this.#sql) as Record<string, string | null>[];
    return cols.map(col => Object.assign(Object.create(null) as Record<string, string | null>, col));
  }
  #releaseCursor() {
    const state = this.#cursor;
    if (!state) return;
    const cursor = state.cursor;
    this.#access(cursor !== undefined);
    if (cursor !== undefined) this.#execute("return", cursor);
    this.#cursors.unregister(state);
    state.cursor = undefined;
    this.#cursor = undefined;
  }
  #reset() {
    this.#check();
    this.#access();
    this.#releaseCursor();
    return ++this.#revision;
  }
  close() { this.#check(); this.#releaseCursor(); this.#closed = true; }
  [Symbol.dispose]() { if (!this.#closed && this.#valid()) this.close(); }
  setReadBigInts(value: boolean) { this.#check(); check(value, "readBigInts", "boolean"); this.#large = value; }
  setReturnArrays(value: boolean) { this.#check(); check(value, "returnArrays", "boolean"); this.#arrays = value; }
  setAllowBareNamedParameters(value: boolean) { this.#check(); check(value, "enabled", "boolean"); this.#bare = value; }
  setAllowUnknownNamedParameters(value: boolean) { this.#check(); check(value, "enabled", "boolean"); this.#unknown = value; }

  #bindings(args: Arguments) {
    this.#check();
    if (taggedStatements.has(this)) {
      if (args.length !== this.#names.length) {
        throw invalid("SQLite parameters must be bound using template literal placeholders.", "ERR_INVALID_ARG_VALUE");
      }
      return args.map((value, index) => encode(value as Parameter, index + 1));
    }
    const values: Encoded[] = this.#names.map(() => null);
    const first = args[0];
    const named = first && (typeof first === "object" || typeof first === "function") && !ArrayBuffer.isView(first) && !rawBuffer(first) ? first : undefined;
    if (named) {
      const keys = Object.keys(named);
      const indices = new Map<string, number>();
      const aliases = new Map<string, string>();
      for (const [index, name] of this.#names.entries()) {
        if (name === null) continue;
        indices.set(name, index);
        if (!this.#bare) continue;
        const bare = name.slice(1);
        const other = aliases.get(bare);
        if (other !== undefined && other !== name) {
          throw invalid("Cannot create bare named parameter '" + bare + "' because of conflicting names '" +
            other + "' and '" + name + "'.", "ERR_INVALID_STATE");
        }
        aliases.set(bare, name);
      }
      for (const key of keys) {
        let index = indices.get(key);
        if (index === undefined && this.#bare) {
          const full = aliases.get(key);
          if (full !== undefined) index = indices.get(full);
        }
        if (index === undefined) {
          if (this.#unknown) continue;
          throw invalid("Unknown named parameter '" + key + "'", "ERR_INVALID_STATE");
        }
        values[index] = encode(named[key] as Parameter, index + 1);
      }
    }
    let index = 0;
    for (let position = named ? 1 : 0; position < args.length; position++) {
      while (index < this.#names.length) {
        const name = this.#names[index];
        if (name === null || name?.startsWith("?")) break;
        index++;
      }
      const value = encode(args[position] as Parameter, index + 1);
      if (index >= this.#names.length) throw invalid("unrecognized parameter", "ERR_INVALID_STATE");
      values[index] = value;
      index++;
    }
    return values;
  }

  #row(names: Rows["names"], row: Rows["rows"][number]) {
    const values = row.map(value => decode(value, this.#large));
    if (this.#arrays) return values;
    const result: Record<string, unknown> = Object.create(null);
    names.forEach((name, index) => { result[name] = values[index]; });
    return result;
  }

  #rows(method: string, args: Arguments) {
    const {names, rows} = this.#execute(method, this.#sql, this.#bindings(args)) as Rows;
    return rows.map(row => this.#row(names, row));
  }

  get(...args: Arguments) { this.#reset(); return this.#rows("get", args)[0]; }
  all(...args: Arguments) { this.#reset(); return this.#rows("all", args); }
  iterate(...args: Arguments) {
    const revision = this.#reset();
    const check = () => {
      this.#access();
      this.#check();
      if (this.#revision !== revision) throw invalid("iterator was invalidated", "ERR_INVALID_STATE");
    };
    const bindings = this.#bindings(args);
    check();
    this.#last = bindings;
    const state: CursorState = {id:this.#databaseId, cursor:undefined};
    let names: string[] = [];
    let nested: Encoded[][] | undefined;
    let index = 0;
    let done = false;
    const finalized = () => {
      if (this.#closed || !this.#valid()) throw invalid("statement has been finalized", "ERR_INVALID_STATE");
    };
    const drained = () => Object.assign(Object.create(null) as object, {done:true as const, value:null});
    const end = () => {
      finalized();
      if (!done) {
        this.#access();
        this.#check();
        if (this.#cursor === state) this.#releaseCursor();
        done = true;
      }
      nested = undefined;
      return drained();
    };
    const next = () => {
      finalized();
      if (done) return drained();
      check();
      if (state.cursor !== undefined) this.#access(true);
      let row: Encoded[] | null;
      try {
        if (nested) {
          row = nested[index++] ?? null;
        } else if (state.cursor === undefined) {
          const start = this.#execute("iterate", this.#sql, bindings) as CursorStart | Rows;
          names = start.names;
          if ("rows" in start) {
            nested = start.rows;
            row = nested[index++] ?? null;
          } else if ((row = start.row) !== null) {
            state.cursor = start.cursor;
            this.#cursor = state;
            this.#cursors.register(iterator, state, state);
          }
        } else {
          row = this.#execute("next", state.cursor) as Encoded[] | null;
        }
        if (row !== null) {
          return Object.assign(Object.create(null) as object, {done:false as const, value:this.#row(names, row)});
        }
      } catch (error) {
        done = true;
        nested = undefined;
        if (this.#cursor === state) {
          // A failure may have preceded dispatch. Native return is idempotent.
          try { this.#releaseCursor(); } catch { /* keep the original error */ }
          this.#cursors.unregister(state);
          this.#cursor = undefined;
          state.cursor = undefined;
        }
        throw error;
      }
      done = true;
      nested = undefined;
      this.#cursors.unregister(state);
      if (this.#cursor === state) this.#cursor = undefined;
      state.cursor = undefined;
      return drained();
    };
    const iterator = {next, return:end, [Symbol.iterator]() {return this;}};
    Object.setPrototypeOf(iterator, Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())));
    return iterator;
  }
  run(...args: Arguments) {
    this.#reset();
    const result = this.#execute("run", this.#sql, this.#bindings(args)) as {changes: string, lastInsertRowid: string};
    return {
      changes: this.#large ? BigInt(result.changes) : Number(result.changes),
      lastInsertRowid: this.#large ? BigInt(result.lastInsertRowid) : Number(result.lastInsertRowid)
    };
  }
}

export class Session {
  #closed = false;
  readonly #call: (op: string) => unknown;
  constructor(token: symbol, call: (op: string) => unknown) {
    if (token !== construct) throw invalid("Illegal constructor", "ERR_ILLEGAL_CONSTRUCTOR");
    this.#call = op => {
      if (this.#closed) throw invalid("session is not open", "ERR_INVALID_STATE");
      return call(op);
    };
  }
  changeset() { return this.#call("changeset") as Uint8Array; }
  patchset() { return this.#call("patchset") as Uint8Array; }
  close() { this.#call("endSession"); this.#closed = true; }
}

class SQLTagStore {
  readonly #entries = new Map<string, StatementSync>();
  readonly #check: () => void;
  readonly #db: DatabaseSync;
  readonly #capacity: number;
  declare readonly db: DatabaseSync;
  declare readonly capacity: number;
  declare readonly size: number;
  constructor(token: symbol, db: DatabaseSync, capacity: number, check: () => void) {
    if (token !== construct) throw invalid("Illegal constructor", "ERR_ILLEGAL_CONSTRUCTOR");
    this.#db = db;
    this.#capacity = capacity;
    this.#check = check;
    Object.defineProperties(this, {
      db: {enumerable:true, configurable:false, get: () => this.#db},
      capacity: {enumerable:true, configurable:false, get: () => this.#capacity},
      size: {enumerable:true, configurable:false, get: () => this.#entries.size}
    });
  }
  clear() { this.#entries.clear(); }
  #statement(strings: TemplateStringsArray) {
    this.#check();
    if (!Array.isArray(strings)) {
      throw invalid("First argument must be an array of strings (template literal).");
    }
    const length = strings.length;
    let sql = "";
    for (let i = 0; i < length; i++) {
      const part = strings[i];
      if (typeof part !== "string") throw invalid("Template literal parts must be strings.");
      if (i !== 0) sql += "?";
      sql += part;
    }
    if (!sql.replace(/(?:--[^\n]*|\/\*[\s\S]*?\*\/|[;\s])/g, "")) {
      throw invalid("SQL contains no statements", "ERR_INVALID_ARG_VALUE");
    }
    this.#check();
    const entry = this.#entries.get(sql) ?? this.#db.prepare(sql);
    this.#entries.delete(sql);
    if (this.#entries.size >= this.#capacity) {
      const oldest = this.#entries.keys().next();
      if (!oldest.done) this.#entries.delete(oldest.value);
    }
    this.#entries.set(sql, entry);
    taggedStatements.add(entry);
    return entry;
  }
  get(sql: TemplateStringsArray, ...args: Parameter[]) { return this.#statement(sql).get(...args); }
  all(sql: TemplateStringsArray, ...args: Parameter[]) { return this.#statement(sql).all(...args); }
  iterate(sql: TemplateStringsArray, ...args: Parameter[]) { return this.#statement(sql).iterate(...args); }
  run(sql: TemplateStringsArray, ...args: Parameter[]) { return this.#statement(sql).run(...args); }
}

const release = new FinalizationRegistry<number>(id => {
  try {
    // Dropping a suspended statement may request a window finalizer.
    // The database has no live JS owner. Drain replies without user code.
    let response: unknown = taskSync("sqlite.close", [id]);
    while (response && typeof response === "object" && Object.hasOwn(response, "callback")) {
      response = taskSync("sqlite.resume", [false, null]);
    }
  } catch {
    // The host may already have disposed the database or the instance.
  }
});

export class DatabaseSync {
  #id: number | undefined;
  readonly #options: Options;
  readonly limits: Record<string, number> = {};
  constructor(path: string | Buffer, options: Options = {}) {
    if (Buffer.isBuffer(path) && Buffer.compare(path, Buffer.from(":memory:")) === 0) path = ":memory:";
    if (path !== ":memory:") throw invalid("Only :memory: is available", "EACCES");
    checkOptions(options, {open:"boolean", readOnly:"boolean", timeout:"number", defensive:"boolean",
      enableForeignKeyConstraints:"boolean", enableDoubleQuotedStringLiterals:"boolean",
      readBigInts:"boolean", returnArrays:"boolean", allowBareNamedParameters:"boolean",
      allowUnknownNamedParameters:"boolean", allowExtension:"boolean"});
    if (options.limits !== undefined) check(options.limits, "options.limits", "object");
    for (const key of ["length","sqlLength","column","exprDepth","compoundSelect","vdbeOp","functionArg",
      "attach","likePatternLength","variableNumber","triggerDepth"]) {
      const initial = options.limits?.[key];
      if (initial !== undefined) {
        if (!Number.isInteger(initial)) throw invalid('The "options.limits.'+key+'" argument must be an integer.');
        if (initial < 0) throw invalid('The "options.limits.'+key+'" argument must be non-negative.', "ERR_OUT_OF_RANGE");
      }
      Object.defineProperty(this.limits, key, {enumerable:true,
        get: () => this.#call("sqlite.limit", [this.#handle(), key]),
        set: (value: number) => {
          const id = this.#handle();
          if (value !== Infinity && !Number.isInteger(value)) throw invalid("Limit value must be a non-negative integer or Infinity");
          if (value < 0) throw invalid("Limit value must be non-negative", "ERR_OUT_OF_RANGE");
          const effective = this.#call("sqlite.limit", [id, key, Math.min(value, 0x7fffffff)]) as number;
          if (this.#options.limits) this.#options.limits[key] = effective;
        }});
    }
    this.#options = {...options, limits:{...options.limits}};
    if (options.open !== false) this.open();
  }
  get isOpen() { return this.#id !== undefined; }
  get isTransaction() { return this.#call("sqlite.transaction", [this.#handle()]) as boolean; }
  #cursors = new FinalizationRegistry<CursorState>(state => {
    const cursor = state.cursor;
    if (cursor === undefined || this.#id !== state.id) return;
    try {
      this.#call("sqlite.return", [state.id, cursor]);
      state.cursor = undefined;
    } catch {
      // The database may already have released the cursor.
    }
  });
  // Window values and inverse steps can span many next() calls. Each
  // statement has its own group number space, including nested queries.
  #cursorGroups = new Map<number, {groups: Map<number, unknown>, next: number, profile?: Profile}>();
  #callbacks = new Map<number, Registration>();
  #serial = 0;
  #authorizer: Callback | null = null;
  #active: string | undefined;
  #publishProfile({sql,start}: Profile) {
    if (!queries.hasSubscribers) return;
    const duration = Math.round((performance.now() - start) * 1e6);
    const previous = profiling;
    const active = this.#active;
    profiling = this;
    this.#active = "profile";
    callbackDepth++;
    try {
      queries.publish({__proto__:null, sql, database:this, duration});
    } finally {
      callbackDepth--;
      this.#active = active;
      profiling = previous;
    }
  }
  #access(live = false) {
    if (live && callbackDepth) throw invalid("SQLite operation in progress", "ERR_INVALID_STATE");
    if (this.#active === "authorize") {
      throw invalid("database cannot be accessed from an authorizer callback", "ERR_INVALID_STATE");
    }
  }
  #call(method: string, args: unknown[], input?: Uint8Array, changeset?: ChangesetCallbacks): unknown {
    this.#access();
    if (profiling && (profiling !== this || callbackDepth >= 8 || !profileQueries.has(method))) {
      throw invalid("SQLite operation in progress", "ERR_INVALID_STATE");
    }
    const cursor = method === "sqlite.next" || method === "sqlite.return" ? args[1] as number : undefined;
    const scope = (cursor === undefined ? undefined : this.#cursorGroups.get(cursor)) ??
      {groups: new Map<number, unknown>(), next: 0};
    const {groups} = scope;
    const invoke = ([phase, id, key, values]: Invocation) => {
      if (phase === "profile") {
        const [sql, duration] = values;
        if (method !== "sqlite.exec" || args[2] !== true ||
            typeof sql !== "string" || typeof duration !== "number") {
          throw invalid("Unknown SQLite callback", "ERR_INVALID_STATE");
        }
        if (queries.hasSubscribers) queries.publish({__proto__:null, sql, database:this, duration});
        return null;
      }
      if (phase === "filter") {
        const table = values[0];
        if (!changeset?.filter || typeof table !== "string") {
          throw invalid("Unknown SQLite callback", "ERR_INVALID_STATE");
        }
        return !!Reflect.apply(changeset.filter, null, [table]);
      }
      if (phase === "conflict") {
        if (!changeset?.onConflict) throw invalid("Unknown SQLite callback", "ERR_INVALID_STATE");
        const action = Reflect.apply(changeset.onConflict, null, [id]);
        if (action !== constants.SQLITE_CHANGESET_ABORT && action !== constants.SQLITE_CHANGESET_REPLACE &&
            action !== constants.SQLITE_CHANGESET_OMIT) {
          throw Object.assign(invalid("bad parameter or other API misuse", "ERR_SQLITE_ERROR"), {errcode:21});
        }
        return action;
      }
      if (phase === "authorize") {
        const fn = this.#authorizer;
        const code = fn?.(...values);
        if (typeof code !== "number" || !Number.isInteger(code)) {
          throw Error("Authorizer callback must return an integer authorization code");
        }
        if (![0, 1, 2].includes(code)) throw Error("Authorizer callback returned a invalid authorization code");
        return code;
      }
      const registration = this.#callbacks.get(id);
      if (!registration) throw invalid("Unknown SQLite callback", "ERR_INVALID_STATE");
      const {fn, options} = registration;
      const inputs = values.map(v => decode(v, !!options.useBigIntArguments));
      if (phase === "scalar" && fn) return returned(fn(...inputs));
      if (phase === "start") {
        const start = options.start;
        groups.set(++scope.next, typeof start === "function" ? start() : start);
        return scope.next;
      }
      const state = groups.get(key);
      if (phase === "step" || phase === "inverse") {
        const reducer = options[phase];
        if (!reducer) throw invalid("Missing aggregate callback", "ERR_INVALID_STATE");
        groups.set(key, reducer(state, ...inputs));
        return null;
      }
      if (phase !== "value") groups.delete(key);
      if (phase === "release") return null;
      const result = options.result;
      return returned(result ? result(state) : state);
    };
    // On a callback exception, drain SQLite's finalizers without calling
    // more user code, then throw the original JS value (even undefined).
    let failed = false, failure: unknown;
    try {
      let response: unknown = taskSync(method, args, input);
      while (response && typeof response === "object" && Object.hasOwn(response, "callback")) {
        const request = (response as {callback:Invocation}).callback;
        const active = this.#active;
        this.#active = request[0];
        callbackDepth++;
        let value: unknown;
        try {
          if (!failed) value = invoke(request);
        } catch (error) {
          failed = true;
          failure = error;
        } finally {
          callbackDepth--;
          this.#active = active;
        }
        response = taskSync("sqlite.resume", [!failed, value]);
      }
      if (failed) throw failure;
      if (method === "sqlite.iterate") {
        const start = response as CursorStart;
        if (start.row !== null) this.#cursorGroups.set(start.cursor, scope);
      } else if (cursor !== undefined) {
        if (method === "sqlite.return" || response === null) {
          const profile = this.#cursorGroups.get(cursor)?.profile;
          this.#cursorGroups.delete(cursor);
          if (profile) this.#publishProfile(profile);
        }
      } else if (method === "sqlite.close" || method === "sqlite.authorizer" || method === "sqlite.deserialize") {
        this.#cursorGroups.clear();
      }
      return response;
    } catch (error) {
      if (cursor !== undefined) this.#cursorGroups.delete(cursor);
      if (failed) throw failure;
      if (error instanceof Error && error.message.startsWith("ERR_SQLITE_ERROR: ")) {
        error.message = error.message.slice("ERR_SQLITE_ERROR: ".length);
      }
      throw error;
    }
  }
  setAuthorizer(callback: Callback | null) {
    const id = this.#handle();
    if (callback !== null) check(callback, "callback", "function");
    this.#call("sqlite.authorizer", [id, callback !== null]);
    this.#authorizer = callback;
  }
  #register(id: number, name: string, options: FunctionOptions, fn?: Callback) {
    const arity = options.varargs ? -1 : fn ? fn.length :
      Math.max(0, (options.step?.length ?? 1)-1, (options.inverse?.length ?? 1)-1);
    if (this.#handle() !== id) throw invalid("database is not open", "ERR_INVALID_STATE");
    const key = ++this.#serial;
    const flags = {deterministic:options.deterministic, directOnly:options.directOnly};
    const kind = fn ? "scalar" : options.inverse ? "window" : "aggregate";
    const request = [id, name, arity, flags, key, kind];
    this.#call("sqlite.register", request);
    for (const [old, entry] of this.#callbacks) {
      if (entry.name === name && entry.arity === arity) this.#callbacks.delete(old);
    }
    this.#callbacks.set(key, {request, fn, name, arity, options});
  }
  function(name: string, options: FunctionOptions | Callback, fn?: Callback) {
    const id = this.#handle();
    check(name, "name", "string");
    let snapshot: FunctionOptions;
    if (arguments.length < 3) {
      fn = options as Callback;
      snapshot = Object.create(null);
    } else {
      snapshot = readFunctionOptions(options as FunctionOptions, false);
    }
    check(fn, "function", "function");
    this.#register(id, name, snapshot, fn);
  }
  aggregate(name: string, options: FunctionOptions) {
    const id = this.#handle();
    check(name, "name", "string");
    const snapshot = readFunctionOptions(options, true);
    this.#register(id, name, snapshot);
  }
  #handle() {
    this.#access();
    if (this.#id === undefined) throw invalid("database is not open", "ERR_INVALID_STATE");
    return this.#id;
  }
  open() {
    if (this.isOpen) throw invalid("database is already open", "ERR_INVALID_STATE");
    this.#id = this.#call("sqlite.open", [":memory:", this.#options]) as number;
    release.register(this, this.#id, this);
  }
  close() {
    if (this.#active) throw invalid("database cannot be closed while in a callback", "ERR_INVALID_STATE");
    this.#call("sqlite.close", [this.#handle()]);
    this.#callbacks.clear();
    this.#authorizer = null;
    release.unregister(this);
    this.#id = undefined;
  }
  location(dbName = "main") {
    this.#handle();
    check(dbName, "dbName", "string");
    return null;
  }
  enableDefensive(active: boolean) {
    check(active, "active", "boolean");
    this.#call("sqlite.defensive", [this.#handle(), active]);
    this.#options.defensive = active;
  }
  enableLoadExtension(allow: boolean) {
    this.#handle();
    check(allow, "allow", "boolean");
    if (allow && !this.#options.allowExtension) throw invalid("Cannot enable extension loading because it was disabled at database creation.", "ERR_INVALID_STATE");
  }
  loadExtension(_path: string) {
    this.#handle();
    throw invalid("extension loading is not allowed", "ERR_INVALID_STATE");
  }
  exec(sql: string) {
    check(sql, "sql", "string");
    const trace = queries.hasSubscribers;
    const id = this.#handle();
    this.#call("sqlite.exec", trace ? [id, sql, true] : [id, sql]);
  }
  [Symbol.dispose]() { if (this.isOpen) this.close(); }
  prepare(sql: string, options: Pick<Options, "allowBareNamedParameters" | "allowUnknownNamedParameters" | "readBigInts" | "returnArrays"> = {}) {
    checkOptions(options, {allowBareNamedParameters:"boolean", allowUnknownNamedParameters:"boolean",
      readBigInts:"boolean", returnArrays:"boolean"});
    check(sql, "sql", "string");
    const id = this.#handle();
    return new StatementSync(construct, sql, (method, source, bindings) => {
      const args = typeof source === "number" ? [id, source] : [id, source, bindings];
      // A query inside a SQLite callback uses the existing nested reply
      // channel, which cannot transfer a live cursor to the outer operation.
      if (method === "iterate" && this.#active) method = "all";
      const trace = queries.hasSubscribers && ["get","all","run","iterate"].includes(method);
      const expanded = trace ? this.#call("sqlite.expanded",args) : undefined;
      const start = trace ? performance.now() : 0;
      const result = this.#call("sqlite." + method, args);
      if (trace) {
        const profile = {sql:typeof expanded === "string" ? expanded : String(source), start};
        // Only a live, nonempty iterator defers completion. A nested query
        // is materialized by the callback channel and has no live cursor.
        const cursor = method === "iterate" ? result as CursorStart : undefined;
        const scope = cursor && cursor.row !== null ? this.#cursorGroups.get(cursor.cursor) : undefined;
        if (scope) scope.profile = profile;
        else this.#publishProfile(profile);
      }
      return result;
    }, {...this.#options, ...options}, () => this.#id === id, live => this.#access(live), id, this.#cursors);
  }
  createTagStore(maxSize = 1000) {
    const id = this.#handle();
    if (!Number.isSafeInteger(maxSize) || maxSize < 1 || maxSize > 0x7fffffff) {
      throw invalid('The "maxSize" argument must be a positive integer.', "ERR_OUT_OF_RANGE");
    }
    return new SQLTagStore(construct, this, maxSize, () => {
      if (this.#id !== id) throw invalid("database is not open", "ERR_INVALID_STATE");
      this.#access();
    });
  }
  createSession(options: {table?: string, db?: string} = {}) {
    const id = this.#handle();
    check(options, "options", "object");
    let table: typeof options.table;
    if (Object.hasOwn(options, "table")) {
      table = options.table;
      check(table, "options.table", "string");
    }
    let db: typeof options.db;
    if (Object.hasOwn(options, "db")) {
      db = options.db;
      check(db, "options.db", "string");
    }
    if (this.#id !== id) throw invalid("database is not open", "ERR_INVALID_STATE");
    const session = this.#call("sqlite.session", [id, db, table]);
    return new Session(construct, op => {
      if (this.#id !== id) throw invalid("database is not open", "ERR_INVALID_STATE");
      return this.#call("sqlite." + op, [id, session]);
    });
  }
  applyChangeset(changeset: Uint8Array, options: Partial<ChangesetCallbacks> = {}) {
    const id = this.#handle();
    if (!(changeset instanceof Uint8Array)) throw invalid('The "changeset" argument must be a Uint8Array.');
    check(options, "options", "object");
    // Node reads onConflict first, and only looks up an own filter. Retain
    // each validated callback so accessors cannot substitute a different value.
    const onConflict = options.onConflict;
    if (onConflict !== undefined) check(onConflict, "options.onConflict", "function");
    let filter: typeof options.filter;
    if (Object.hasOwn(options, "filter")) {
      filter = options.filter;
      check(filter, "options.filter", "function");
    }
    if (this.#id !== id) throw invalid("database is not open", "ERR_INVALID_STATE");
    // A callback may transfer or overwrite the original ArrayBuffer.
    const bytes = new Uint8Array(changeset);
    return this.#call("sqlite.apply", [id, !!filter, !!onConflict], bytes, {filter, onConflict}) as boolean;
  }
  serialize(dbName = "main") {
    check(dbName, "dbName", "string");
    if (dbName !== "main") throw invalid("not an error", "ERR_SQLITE_ERROR");
    return this.#call("sqlite.serialize", [this.#handle()]) as Uint8Array;
  }
  deserialize(buffer: Uint8Array, options: {dbName?: string, readOnly?: boolean} = {}) {
    if (this.#active) throw invalid("database cannot be deserialized while in a callback", "ERR_INVALID_STATE");
    this.#handle();
    if (!(buffer instanceof Uint8Array)) throw invalid('The "buffer" argument must be a Uint8Array.');
    if (!buffer.length) throw invalid('The "buffer" argument must not be empty.', "ERR_INVALID_ARG_VALUE");
    checkOptions(options, {readOnly:"boolean", dbName:"string"});
    if (options.dbName && options.dbName !== "main") throw invalid("unknown database " + options.dbName, "ERR_SQLITE_ERROR");
    this.#call("sqlite.deserialize", [this.#handle(), {...this.#options, readOnly:options.readOnly ?? this.#options.readOnly},
      Array.from(this.#callbacks.values(), entry => entry.request)], buffer);
  }
}

type BackupOptions = {source?: string, target?: string, rate?: number,
  progress?: (info: {totalPages: number, remainingPages: number}) => void};

export function backup(sourceDb: DatabaseSync, path: string | URL | Uint8Array, options: BackupOptions = {}) {
  if (!(sourceDb instanceof DatabaseSync)) throw invalid('The "sourceDb" argument must be an object.');
  if (path instanceof Uint8Array) path = Buffer.from(path).toString();
  if (typeof path === "string" ? path.includes("\0") : !(path instanceof URL)) {
    throw invalid('The "path" argument must be a string, Uint8Array, or URL without null bytes.');
  }
  checkOptions(options, {source:"string", target:"string", progress:"function"});
  const {rate = 100, progress, source = "main", target = "main"} = options;
  if (!Number.isInteger(rate)) throw invalid('The "options.rate" argument must be an integer.');
  if (rate < 1) throw invalid('The "options.rate" argument must be a positive integer.', "ERR_OUT_OF_RANGE");
  const destination = path;
  return (async () => {
    if (source !== "main" || target !== "main") {
      throw invalid("unknown database " + (source !== "main" ? source : target), "ERR_SQLITE_ERROR");
    }
    const bytes = sourceDb.serialize();
    const header = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const size = header.getUint16(16);
    const totalPages = bytes.length / (size === 1 ? 65536 : size);
    for (let remainingPages = totalPages - rate; progress && remainingPages > 0; remainingPages -= rate) {
      await Promise.resolve();
      progress({totalPages, remainingPages});
    }
    // The filesystem adapter resolves the application's virtual path and
    // checks storage permissions. No filename is passed to the SQLite VFS.
    const files = process.getBuiltinModule("fs");
    if (!files) throw invalid("SQLite backup requires filesystem access", "EACCES");
    await files.promises.writeFile(destination, bytes);
    return totalPages;
  })();
}
