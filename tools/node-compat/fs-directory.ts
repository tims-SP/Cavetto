// Spec: docs/specs/node-compat.md. The host supplies a bounded directory snapshot.
import {posix} from "node:path";
import {Buffer} from "node:buffer";
import {inspect} from "node:util";
import {invalidType} from "./module-errors.ts";
type Callback<T> = (error: unknown, value?: T) => void;
function closed() {
  return Object.assign(Error("Directory handle was closed"), {code:"ERR_DIR_CLOSED"});
}
export function assertEncoding(options:unknown) {
  const enc = typeof options === "string" ? options : (options as {encoding?:string}|null|undefined)?.encoding;
  if (enc && enc !== "buffer" && !Buffer.isEncoding(enc)) {
    throw Object.assign(new TypeError("The argument 'encoding' is invalid encoding. Received " + inspect(enc)), {code:"ERR_INVALID_ARG_VALUE"});
  }
}
export function dirOptions(options:{bufferSize?:number;encoding?:string}|string = {}) {
  assertEncoding(options);
  if (typeof options === "string") return {encoding:options,withFileTypes:true};
  const {bufferSize = 32} = options;
  if (typeof bufferSize !== "number") throw invalidType("options.bufferSize","number",bufferSize);
  if (!Number.isInteger(bufferSize) || bufferSize < 1 || bufferSize > 0xffff_ffff) {
    throw Object.assign(new RangeError("Invalid options.bufferSize"), {code:"ERR_OUT_OF_RANGE"});
  }
  return {...options, withFileTypes:true};
}

type Entry={name:string|Uint8Array;prefix:string;file:boolean;directory:boolean;symlink:boolean;socket:boolean};
type DirentLike={parentPath:string;name:string|Uint8Array;isDirectory():boolean};
type Batch={path:string;items:(string|Uint8Array|number)[];cursor:number};

export class Dir<T extends DirentLike> {
  readonly #path: string;
  readonly #batchSize:number;
  readonly #recursive:boolean;
  readonly #root:Batch;
  readonly #children=new Map<string,Batch>();
  readonly #queue:Batch[]=[];
  readonly #makeEntry:(path:string,name:string|Uint8Array,type:number)=>T;
  #entries: T[] | undefined=[];
  #cursor = 0;
  #pending = 0;

  constructor(path:string,entries:Entry[],options:{bufferSize?:number;recursive?:boolean},
    makeEntry:(path:string,name:string|Uint8Array,type:number)=>T) {
    if(path===undefined)throw Object.assign(new TypeError('The "handle" argument must be specified'),{code:"ERR_MISSING_ARGS"});
    this.#path=path;
    this.#makeEntry=makeEntry;
    this.#batchSize=options.bufferSize??32;
    this.#recursive=options.recursive===true;
    this.#root={path,items:[],cursor:0};
    // Keep the Rust snapshot and its aggregate byte and entry limits. Split
    // the snapshot into the per-directory batches used by Node's Dir reader.
    for(const e of entries) {
      let batch=this.#root;
      if(e.prefix) {
        const parent=posix.join(path,e.prefix);
        batch=this.#children.get(parent)??{path:parent,items:[],cursor:0};
        this.#children.set(parent,batch);
      }
      batch.items.push(e.name,e.file?1:e.directory?2:e.symlink?3:e.socket?5:0);
    }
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

  processReadResult(path:string,result:readonly (string|Uint8Array|number)[]) {
    if(!this.#entries) throw closed();
    const entries=this.#entries;
    const start=entries.length;
    try {
      for(let i=0;i<result.length;i+=2) {
        const name=result[i],kind=result[i+1];
        if(name===undefined||typeof name==="number"||typeof kind!=="number") throw new TypeError("Invalid directory record");
        entries.push(this.#makeEntry(path,name,kind));
      }
    } catch(error) {
      entries.length=start;
      throw error;
    }
  }
  readSyncRecursive(dirent:T) {
    if(!this.#entries) throw closed();
    if(typeof dirent.name!=="string")throw invalidType("path","string",dirent.name);
    const path=posix.join(dirent.parentPath,dirent.name);
    const batch=this.#children.get(path);
    if(batch) {
      this.#children.delete(path);
      this.#queue.push(batch);
    }
  }
  #fill(batch:Batch) {
    const end=Math.min(batch.items.length,batch.cursor+2*this.#batchSize);
    if(end===batch.cursor) return false;
    const result=batch.items.slice(batch.cursor,end);
    batch.cursor=end;
    this.processReadResult(batch.path,result);
    return true;
  }
  #next() {
    const entries=this.#entries;
    if(!entries) throw closed();
    if(this.#cursor===entries.length) entries.length=this.#cursor=0;
    while(this.#queue.length) {
      const child=this.#queue.shift()!;
      if(this.#fill(child)) this.#queue.push(child);
      if(this.#cursor<entries.length) break;
    }
    if(this.#cursor===entries.length&&this.#root.cursor<this.#root.items.length) this.#fill(this.#root);
    if(this.#cursor===entries.length) return null;
    const entry=entries[this.#cursor++]!;
    if(this.#recursive&&entry.isDirectory()) this.readSyncRecursive(entry);
    return entry;
  }
  #release() {
    this.#entries=undefined;
    this.#root.items.length=this.#queue.length=0;
    this.#children.clear();
  }
  readSync() {this.#checkSync(); return this.#next();}
  read(callback?:Callback<T|null>) {
    if (callback !== undefined && !this.#entries) throw closed();
    return this.#enqueue(()=>this.#next(),callback);
  }
  closeSync() {this.#checkSync(); this.#release();}
  close(callback?:Callback<void>) {
    if (callback !== undefined && typeof callback !== "function") throw invalidType("callback","function",callback);
    if (!this.#entries || this.#pending) return this.#enqueue(()=>{this.#release();},callback);
    this.#release();
    if (callback === undefined) return Promise.resolve();
    Promise.resolve().then(()=>callback(null));
  }
  [Symbol.dispose]() {if (this.#entries) this.closeSync();}
  async [Symbol.asyncDispose]() {if (this.#entries) await this.close();}
  async *entries() {
    try {
      for (let next = await this.read(); next != null; next = await this.read()) yield next;
    } finally {
      await this.close();
    }
  }
}
Object.defineProperty(Dir.prototype,Symbol.asyncIterator,{value:Dir.prototype.entries,writable:true,configurable:true});
