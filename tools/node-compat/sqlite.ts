// Spec: docs/specs/node-compat.md. A connection lives only in this application's generation.
import { Buffer } from "buffer";
import { taskSync } from "./bridge.cjs";

type Parameter = string | number | bigint | null | ArrayBufferView;
type Arguments = (Parameter | Record<string, Parameter>)[];
type Encoded = string | number | null | { int: string } | { blob: string };
type Rows = {names: string[], rows: Encoded[][]};
type Execute = (method: string, sql: string, bindings?: Encoded[]) => unknown;
const construct = Symbol("database.prepare");

function invalid(message: string, code = "ERR_INVALID_ARG_TYPE") {
  return Object.assign(new TypeError(message), { code });
}

function encode(value: Parameter): Encoded {
  if (value === null || typeof value === "string") return value;
  if (typeof value === "bigint") {
    if (BigInt.asIntN(64, value) !== value) throw invalid("integer out of range", "ERR_OUT_OF_RANGE");
    return {int: String(value)};
  }
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (ArrayBuffer.isView(value)) {
    return {blob: Buffer.from(value.buffer, value.byteOffset, value.byteLength).toString("base64")};
  }
  throw invalid("unsupported SQLite value");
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
  #large = false;
  #arrays = false;
  #bare = true;
  #unknown = false;

  constructor(token: symbol, sql: string, execute: Execute) {
    if (token !== construct) throw invalid("Use DatabaseSync.prepare()", "ERR_ILLEGAL_CONSTRUCTOR");
    this.#sql = sql;
    this.#execute = execute;
    this.#names = execute("prepare", sql) as (string | null)[];
  }

  get sourceSQL() { return this.#sql; }
  setReadBigInts(value: boolean) { this.#large = value; }
  setReturnArrays(value: boolean) { this.#arrays = value; }
  setAllowBareNamedParameters(value: boolean) { this.#bare = value; }
  setAllowUnknownNamedParameters(value: boolean) { this.#unknown = value; }

  #bindings(args: Arguments) {
    const first = args[0];
    const named = first && typeof first === "object" && !ArrayBuffer.isView(first) ? first : undefined;
    const unused = new Set(Object.keys(named ?? {}));
    let position = named ? 1 : 0;
    const values = this.#names.map(name => {
      if (!name) {
        if (position >= args.length) return null;
        return encode(args[position++] as Parameter);
      }
      if (!named) return null;
      const key = this.#bare && !Object.hasOwn(named, name) ? name.slice(1) : name;
      if (!Object.hasOwn(named, key)) return null;
      unused.delete(key);
      return encode(named[key] as Parameter);
    });
    if (position < args.length || (!this.#unknown && unused.size)) {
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

export class DatabaseSync {
  #id: number | undefined;
  constructor(path: string, options: {open?: boolean} = {}) {
    if (path !== ":memory:") throw invalid("Only :memory: is available", "EACCES");
    if (Object.keys(options).some(key => key !== "open")) throw invalid("unsupported SQLite options", "ENOTSUP");
    if (options.open !== false) this.open();
  }
  get isOpen() { return this.#id !== undefined; }
  get isTransaction() { return this.isOpen && taskSync("sqlite.transaction", [this.#id]); }
  open() {
    if (this.isOpen) throw invalid("database is already open", "ERR_INVALID_STATE");
    this.#id = taskSync("sqlite.open", [":memory:"]) as number;
  }
  close() {
    if (!this.isOpen) throw invalid("database is closed", "ERR_INVALID_STATE");
    taskSync("sqlite.close", [this.#id]);
    this.#id = undefined;
  }
  #check(sql: string) {
    if (!this.isOpen) throw invalid("database is closed", "ERR_INVALID_STATE");
    if (typeof sql !== "string") throw invalid("SQL must be a string");
  }
  exec(sql: string) {
    this.#check(sql);
    taskSync("sqlite.exec", [this.#id, sql]);
  }
  prepare(sql: string) {
    this.#check(sql);
    const id = this.#id;
    return new StatementSync(construct, sql, (method, source, bindings) => {
      if (this.#id !== id) throw invalid("statement has been finalized", "ERR_INVALID_STATE");
      return taskSync("sqlite." + method, [id, source, bindings]);
    });
  }
}
