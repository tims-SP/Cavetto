// Spec: docs/specs/node-compat.md. The host supplies a bounded directory snapshot.
import {invalidType} from "./module-errors.ts";
type Callback<T> = (error: unknown, value?: T) => void;
function closed() {
  return Object.assign(Error("Directory handle was closed"), {code:"ERR_DIR_CLOSED"});
}
export function dirOptions(options:{bufferSize?:number;encoding?:string}|string = {}) {
  if (typeof options === "string") return {encoding:options,withFileTypes:true};
  const {bufferSize = 32} = options;
  if (typeof bufferSize !== "number") throw invalidType("options.bufferSize","number",bufferSize);
  if (!Number.isInteger(bufferSize) || bufferSize < 1 || bufferSize > 0xffff_ffff) {
    throw Object.assign(new RangeError("Invalid options.bufferSize"), {code:"ERR_OUT_OF_RANGE"});
  }
  return {...options, withFileTypes:true};
}

export class Dir<T> {
  readonly #path: string;
  #entries: T[] | undefined;
  #cursor = 0;
  #pending = 0;

  constructor(path: string, entries: T[]) {
    this.#path = path;
    this.#entries = entries;
  }

  get path() {
    if (!(#path in this)) throw Object.assign(new TypeError("Expected a Dir"),{code:"ERR_INVALID_THIS"});
    return this.#path;
  }

  #checkSync() {
    if (!this.#entries) throw closed();
    if (this.#pending) throw Object.assign(Error("Cannot perform synchronous operation while an asynchronous operation is pending"),
      {code:"ERR_DIR_CONCURRENT_OPERATION"});
  }

  #enqueue<R>(operation:()=>R, callback?:Callback<R>) {
    if (callback !== undefined && typeof callback !== "function") throw invalidType("callback","function",callback);
    this.#pending++;
    const result = Promise.resolve().then(() => {
      this.#pending--;
      if (!this.#entries) throw closed();
      return operation();
    });
    if (callback === undefined) return result;
    result.then(value=>callback(null,value),error=>callback(error));
  }

  #next() {return this.#entries?.[this.#cursor++] ?? null;}
  readSync() {this.#checkSync(); return this.#next();}
  read(callback?:Callback<T|null>) {
    if (callback !== undefined && !this.#entries) throw closed();
    return this.#enqueue(()=>this.#next(),callback);
  }
  closeSync() {this.#checkSync(); this.#entries = undefined;}
  close(callback?:Callback<void>) {
    return this.#enqueue(()=>{this.#entries = undefined;},callback);
  }
  [Symbol.dispose]() {if (this.#entries) this.closeSync();}
  async [Symbol.asyncDispose]() {if (this.#entries) await this.close();}
  async *entries() {
    try {
      for (let next = await this.read(); next != null; next = await this.read()) yield next;
    } finally {
      if (this.#entries) await this.close();
    }
  }
}
Object.defineProperty(Dir.prototype,Symbol.asyncIterator,{value:Dir.prototype.entries,writable:true,configurable:true});
