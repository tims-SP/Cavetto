// Spec: docs/specs/node-compat.md. A connection lives only in this application's generation.
import { Buffer } from "buffer";
import { taskSync } from "./bridge.cjs";

export const constants = require("./linux-constants.json").sqlite as typeof import("node:sqlite").constants;
type Options = {open?: boolean, readOnly?: boolean, enableForeignKeyConstraints?: boolean,
  enableDoubleQuotedStringLiterals?: boolean, defensive?: boolean, readBigInts?: boolean,
  returnArrays?: boolean, allowBareNamedParameters?: boolean, allowUnknownNamedParameters?: boolean,
  timeout?: number, allowExtension?: boolean};
type Parameter = string | number | bigint | boolean | null | ArrayBufferLike | ArrayBufferView;
type Arguments = (Parameter | Record<string, Parameter>)[];
type Encoded = string | number | null | { int: string } | { blob: string };
type Rows = {names: string[], rows: Encoded[][]};
type Execute = (method: string, sql: string, bindings?: Encoded[]) => unknown;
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
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (ArrayBuffer.isView(value)) {
    return {blob: Buffer.from(value.buffer, value.byteOffset, value.byteLength).toString("base64")};
  }
  throw invalid("Provided value cannot be bound to SQLite parameter " + index);
}

function integer(value: string, large: boolean) {
  if (large) return BigInt(value);
  if (!Number.isSafeInteger(Number(value))) throw invalid("setReadBigInts is required", "ERR_OUT_OF_RANGE");
  return Number(value);
}

function decode(value: Encoded, large: boolean) {
  if (!value || typeof value !== "object") return value;
  if ("blob" in value) return new Uint8Array(Buffer.from(value.blob, "base64"));
  return integer(value.int, large);
}

export class StatementSync {
  readonly #sql: string;
  readonly #execute: Execute;
  readonly #names: (string | null)[];
  #closed = false;
  #last: Encoded[];
  #large = false;
  #arrays = false;
  #bare = true;
  #unknown = false;

  readonly #valid: () => boolean;
  constructor(token: symbol, sql: string, execute: Execute, options: Options, readonlyValid: () => boolean) {
    if (token !== construct) throw invalid("Use DatabaseSync.prepare()", "ERR_ILLEGAL_CONSTRUCTOR");
    this.#sql = sql;
    this.#valid = readonlyValid;
    this.#execute = (method, source, bindings) => {
      this.#check();
      const result = execute(method, source, bindings);
      if (bindings) this.#last = bindings;
      return result;
    };
    this.#large = options.readBigInts ?? false;
    this.#arrays = options.returnArrays ?? false;
    this.#bare = options.allowBareNamedParameters ?? true;
    this.#unknown = options.allowUnknownNamedParameters ?? false;
    this.#names = execute("prepare", sql) as (string | null)[];
    this.#last = this.#names.map(() => null);
  }

  #check() {
    if (this.#closed || !this.#valid()) throw invalid("statement has been finalized", "ERR_INVALID_STATE");
  }
  get sourceSQL() { this.#check(); return this.#sql; }
  get expandedSQL() { return this.#execute("expanded", this.#sql, this.#last) as string; }
  columns() {
    const cols = this.#execute("columns", this.#sql) as Record<string, string | null>[];
    return cols.map(col => Object.assign(Object.create(null) as Record<string, string | null>, col));
  }
  close() { this.#check(); this.#closed = true; }
  setReadBigInts(value: boolean) { this.#check(); check(value, "readBigInts", "boolean"); this.#large = value; }
  setReturnArrays(value: boolean) { this.#check(); check(value, "returnArrays", "boolean"); this.#arrays = value; }
  setAllowBareNamedParameters(value: boolean) { this.#check(); check(value, "enabled", "boolean"); this.#bare = value; }
  setAllowUnknownNamedParameters(value: boolean) { this.#check(); check(value, "enabled", "boolean"); this.#unknown = value; }

  #bindings(args: Arguments) {
    this.#check();
    const first = args[0];
    const named = first && typeof first === "object" && !ArrayBuffer.isView(first) && !rawBuffer(first) ? first : undefined;
    const unused = new Set(Object.keys(named ?? {}));
    let position = named ? 1 : 0;
    const aliases = new Map<string, string>();
    const values = this.#names.map((name, index) => {
      if (!name) {
        if (position >= args.length) return null;
        return encode(args[position++] as Parameter, index + 1);
      }
      if (!named) return null;
      if (this.#bare) {
        const bare = name.slice(1);
        const other = aliases.get(bare);
        if (other && other !== name) {
          throw invalid("Cannot create bare named parameter '" + bare + "' because of conflicting names '" +
            other + "' and '" + name + "'.", "ERR_INVALID_STATE");
        }
        aliases.set(bare, name);
      }
      const key = this.#bare && !Object.hasOwn(named, name) ? name.slice(1) : name;
      if (!Object.hasOwn(named, key)) return null;
      unused.delete(key);
      return encode(named[key] as Parameter, index + 1);
    });
    if (!this.#unknown && unused.size) {
      throw invalid("Unknown named parameter '" + unused.values().next().value + "'", "ERR_INVALID_STATE");
    }
    if (position < args.length) {
      throw invalid("unrecognized parameter", "ERR_INVALID_STATE");
    }
    return values;
  }

  #rows(method: string, args: Arguments) {
    const {names, rows} = this.#execute(method, this.#sql, this.#bindings(args)) as Rows;
    return rows.map(row => {
      const values = row.map(value => decode(value, this.#large));
      if (this.#arrays) return values;
      const result: Record<string, unknown> = Object.create(null);
      names.forEach((name, index) => { result[name] = values[index]; });
      return result;
    });
  }

  get(...args: Arguments) { return this.#rows("get", args)[0]; }
  all(...args: Arguments) { return this.#rows("all", args); }
  iterate(...args: Arguments) { return this.all(...args).values(); }
  run(...args: Arguments) {
    const result = this.#execute("run", this.#sql, this.#bindings(args)) as {changes: string, lastInsertRowid: string};
    return {changes: integer(result.changes, this.#large), lastInsertRowid: integer(result.lastInsertRowid, this.#large)};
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
  readonly #valid: () => boolean;
  readonly db: DatabaseSync;
  readonly capacity: number;
  get size() { return this.#entries.size; }
  constructor(db: DatabaseSync, capacity: number, valid: () => boolean) {
    this.db = db;
    this.capacity = capacity;
    this.#valid = valid;
  }
  clear() { this.#entries.clear(); }
  #statement(strings: TemplateStringsArray) {
    if (!this.#valid()) throw invalid("database is not open", "ERR_INVALID_STATE");
    if (!Array.isArray(strings) || strings.some(s => typeof s !== "string")) {
      throw invalid("First argument must be an array of strings (template literal).");
    }
    const sql = strings.join("?");
    const entry = this.#entries.get(sql) ?? this.db.prepare(sql);
    this.#entries.delete(sql);
    if (this.size >= this.capacity) {
      const oldest = this.#entries.keys().next();
      if (!oldest.done) this.#entries.delete(oldest.value);
    }
    this.#entries.set(sql, entry);
    return entry;
  }
  get(sql: TemplateStringsArray, ...args: Parameter[]) { return this.#statement(sql).get(...args); }
  all(sql: TemplateStringsArray, ...args: Parameter[]) { return this.#statement(sql).all(...args); }
  iterate(sql: TemplateStringsArray, ...args: Parameter[]) { return this.#statement(sql).iterate(...args); }
  run(sql: TemplateStringsArray, ...args: Parameter[]) { return this.#statement(sql).run(...args); }
}

const release = new FinalizationRegistry<number>(id => taskSync("sqlite.close", [id]));

export class DatabaseSync {
  #id: number | undefined;
  readonly #options: Options;
  constructor(path: string, options: Options = {}) {
    if (path !== ":memory:") throw invalid("Only :memory: is available", "EACCES");
    checkOptions(options, {open:"boolean", readOnly:"boolean", timeout:"number", defensive:"boolean",
      enableForeignKeyConstraints:"boolean", enableDoubleQuotedStringLiterals:"boolean",
      readBigInts:"boolean", returnArrays:"boolean", allowBareNamedParameters:"boolean",
      allowUnknownNamedParameters:"boolean", allowExtension:"boolean"});
    if (options.allowExtension) throw invalid("extension loading is not allowed", "ERR_INVALID_STATE");
    this.#options = {...options};
    if (options.open !== false) this.open();
  }
  get isOpen() { return this.#id !== undefined; }
  get isTransaction() { return taskSync("sqlite.transaction", [this.#handle()]) as boolean; }
  #handle() {
    if (this.#id === undefined) throw invalid("database is not open", "ERR_INVALID_STATE");
    return this.#id;
  }
  open() {
    if (this.isOpen) throw invalid("database is already open", "ERR_INVALID_STATE");
    this.#id = taskSync("sqlite.open", [":memory:", this.#options]) as number;
    release.register(this, this.#id, this);
  }
  close() {
    taskSync("sqlite.close", [this.#handle()]);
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
    taskSync("sqlite.defensive", [this.#handle(), active]);
    this.#options.defensive = active;
  }
  enableLoadExtension(allow: boolean) {
    this.#handle();
    check(allow, "allow", "boolean");
    if (allow) throw invalid("Cannot enable extension loading because it was disabled at database creation.", "ERR_INVALID_STATE");
  }
  loadExtension(_path: string) {
    this.#handle();
    throw invalid("extension loading is not allowed", "ERR_INVALID_STATE");
  }
  exec(sql: string) {
    check(sql, "sql", "string");
    taskSync("sqlite.exec", [this.#handle(), sql]);
  }
  [Symbol.dispose]() { if (this.isOpen) this.close(); }
  prepare(sql: string, options: Pick<Options, "allowBareNamedParameters" | "allowUnknownNamedParameters" | "readBigInts" | "returnArrays"> = {}) {
    checkOptions(options, {allowBareNamedParameters:"boolean", allowUnknownNamedParameters:"boolean",
      readBigInts:"boolean", returnArrays:"boolean"});
    check(sql, "sql", "string");
    const id = this.#handle();
    return new StatementSync(construct, sql, (method, source, bindings) =>
      taskSync("sqlite." + method, [id, source, bindings]), {...this.#options, ...options}, () => this.#id === id);
  }
  createTagStore(maxSize = 1000) {
    const id = this.#handle();
    if (!Number.isSafeInteger(maxSize) || maxSize < 1 || maxSize > 0x7fffffff) {
      throw invalid('The "maxSize" argument must be a positive integer.', "ERR_OUT_OF_RANGE");
    }
    return new SQLTagStore(this, maxSize, () => this.#id === id);
  }
  createSession(options: {table?: string, db?: string} = {}) {
    const id = this.#handle();
    checkOptions(options, {table:"string", db:"string"});
    const session = taskSync("sqlite.session", [id, options.db, options.table]);
    return new Session(construct, op => {
      if (this.#id !== id) throw invalid("database is not open", "ERR_INVALID_STATE");
      return taskSync("sqlite." + op, [id, session]);
    });
  }
  applyChangeset(changeset: Uint8Array, options: {
    filter?: (table: string) => boolean, onConflict?: (kind: number) => number
  } = {}) {
    const id = this.#handle();
    if (!(changeset instanceof Uint8Array)) throw invalid('The "changeset" argument must be a Uint8Array.');
    checkOptions(options, {filter:"function", onConflict:"function"});
    const {filter, onConflict} = options;
    // Callbacks may transfer the original ArrayBuffer or close this database.
    const bytes = new Uint8Array(changeset);
    const skip: string[] = [];
    if (filter) {
      const tables = taskSync("sqlite.tables", [id], bytes) as string[];
      for (const name of tables) if (!filter(name)) skip.push(name);
    }
    const decisions: number[] = [];
    for (;;) {
      const kind = taskSync("sqlite.apply", [id, skip, decisions], bytes) as number;
      if (!kind) return true;
      const action = onConflict ? onConflict(kind) : constants.SQLITE_CHANGESET_ABORT;
      if (action === constants.SQLITE_CHANGESET_ABORT) return false;
      if (action !== constants.SQLITE_CHANGESET_REPLACE && action !== constants.SQLITE_CHANGESET_OMIT) {
        throw Object.assign(invalid("bad parameter or other API misuse", "ERR_SQLITE_ERROR"), {errcode:21});
      }
      decisions.push(action);
    }
  }
  serialize(dbName = "main") {
    check(dbName, "dbName", "string");
    if (dbName !== "main") throw invalid("not an error", "ERR_SQLITE_ERROR");
    return taskSync("sqlite.serialize", [this.#handle()]) as Uint8Array;
  }
  deserialize(buffer: Uint8Array, options: {dbName?: string, readOnly?: boolean} = {}) {
    this.#handle();
    if (!(buffer instanceof Uint8Array)) throw invalid('The "buffer" argument must be a Uint8Array.');
    if (!buffer.length) throw invalid('The "buffer" argument must not be empty.', "ERR_INVALID_ARG_VALUE");
    checkOptions(options, {readOnly:"boolean", dbName:"string"});
    if (options.dbName && options.dbName !== "main") throw invalid("unknown database " + options.dbName, "ERR_SQLITE_ERROR");
    taskSync("sqlite.deserialize", [this.#handle(), {...this.#options, readOnly:options.readOnly ?? this.#options.readOnly}], buffer);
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
    await process.getBuiltinModule("fs").promises.writeFile(destination, bytes);
    return totalPages;
  })();
}
