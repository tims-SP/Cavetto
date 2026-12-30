// Spec: docs/specs/node-compat.md. The host supplies a bounded directory snapshot.
import {posix} from "node:path";
import {Buffer} from "node:buffer";
import {inspect} from "node:util";
import {invalidType, moduleError} from "./module-errors.ts";
import {received} from "./argument-errors.ts";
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
type Options = {
  encoding?: string;
  signal?: AbortSignal;
  bufferSize?: number;
  recursive?: boolean;
  withFileTypes?: boolean;
};
type Input = Options | string | null | undefined;

export function fileOptions(input: Input): Options {
  if (input == null || typeof input === "function") return Object.create(null);
  if (typeof input === "string") return {encoding: input};
  if (typeof input !== "object") throw invalidType("options", "string or an instance of Object", input);
  return input;
}

export function assertFileSignal(signal: unknown) {
  if (signal !== undefined && (!signal || typeof signal !== "object" || !("aborted" in signal))) {
    throw moduleError("ERR_INVALID_ARG_TYPE",
      'The "options.signal" property must be an instance of AbortSignal. Received ' + received(signal));
  }
}

export function directoryOptions(input: Input, copy = false) {
  const source = fileOptions(input);
  const options = copy ? {...source} : source;
  const encoding = options.encoding;
  assertEncoding({encoding});
  assertFileSignal(options.signal);
  return {encoding, options};
}

export function readdirOptions({encoding, options}: ReturnType<typeof directoryOptions>, promise = false) {
  const {recursive} = options;
  // fs.readdir and readdirSync validate this flag. The promise interface
  // copies its options and uses the flag's truth value.
  if (!promise && recursive != null && typeof recursive !== "boolean") {
    throw invalidType("options.recursive", "boolean", recursive);
  }
  return {encoding, withFileTypes: !!options.withFileTypes, recursive: !!recursive};
}

export function dirOptions({encoding, options}: ReturnType<typeof directoryOptions>) {
  const {bufferSize = 32} = options;
  if (typeof bufferSize !== "number") throw invalidType("options.bufferSize","number",bufferSize);
  if (!Number.isInteger(bufferSize) || bufferSize < 1 || bufferSize > 0xffff_ffff) {
    throw Object.assign(new RangeError("Invalid options.bufferSize"), {code:"ERR_OUT_OF_RANGE"});
  }
  return {encoding, bufferSize, recursive: !!options.recursive, withFileTypes:true};
}

type RawEntry = {name: string; prefix: string; nameBytes?: string; prefixBytes?: string};

// libuv sorts each directory by raw filename bytes. Recursive callback and
// sync readers consume a FIFO of directories, while fs.promises uses a stack.
// Reorder the existing bounded snapshot without opening more directories.
export function orderedEntries<T extends RawEntry>(entries: T[], stack = false) {
  type Group = {parts: string[]; items: {entry: T; bytes: Buffer}[]};
  const groups = new Map<string, Group>();
  for (const entry of entries) {
    const prefix = entry.prefixBytes ? Buffer.from(entry.prefixBytes, "base64") : Buffer.from(entry.prefix);
    // One code unit per byte keeps non-UTF-8 parent names distinct.
    const key = prefix.toString("latin1");
    let group = groups.get(key);
    if (!group) {
      group = {parts: key ? key.split("/") : [], items: []};
      groups.set(key, group);
    }
    const bytes = entry.nameBytes ? Buffer.from(entry.nameBytes, "base64") : Buffer.from(entry.name);
    group.items.push({entry, bytes});
  }
  const ordered = Array.from(groups.values()).sort(({parts: left}, {parts: right}) => {
    const depth = left.length - right.length;
    if (depth && !stack) return depth;
    for (let i = 0; i < Math.min(left.length, right.length); i++) {
      if (left[i] === right[i]) continue;
      const order = left[i]! < right[i]! ? -1 : 1;
      return stack ? -order : order;
    }
    return depth;
  });
  return ordered.flatMap(({items}) =>
    items.sort((a, b) => Buffer.compare(a.bytes, b.bytes)).map(({entry}) => entry));
}

type Path=string|Buffer;
type Entry={name:Path;prefix:Path;file:boolean;directory:boolean;symlink:boolean;socket:boolean};
type DirentLike={parentPath:Path;name:string|Uint8Array;isDirectory():boolean};
type Batch={path:Path;prefix:string;items:(string|Uint8Array|number)[];cursor:number};
type MakeEntry<T>=(path:Path,name:string|Uint8Array,type:number,prefix?:string)=>T;
const rawKey=(name:string|Uint8Array)=>
  (typeof name==="string"?Buffer.from(name):Buffer.from(name.buffer,name.byteOffset,name.byteLength)).toString("latin1");

export class Dir<T extends DirentLike> {
  readonly #path: Path;
  readonly #batchSize:number;
  readonly #recursive:boolean;
  readonly #root:Batch;
  readonly #children=new Map<string,Batch>();
  readonly #queue:Batch[]=[];
  readonly #makeEntry:MakeEntry<T>;
  readonly #subdirectories=new WeakMap<T,string>();
  #entries: T[] | undefined=[];
  #cursor = 0;
  #operations: (() => void)[] | undefined;

  constructor(path:Path,entries:Entry[],options:{bufferSize?:number;recursive?:boolean},
    makeEntry:MakeEntry<T>) {
    if(path===undefined)throw Object.assign(new TypeError('The "handle" argument must be specified'),{code:"ERR_MISSING_ARGS"});
    this.#path=path;
    this.#makeEntry=makeEntry;
    this.#batchSize=options.bufferSize??32;
    this.#recursive=options.recursive===true;
    this.#root={path,prefix:"",items:[],cursor:0};
    // Keep the Rust snapshot and its aggregate byte and entry limits. Split
    // the snapshot into the per-directory batches used by Node's Dir reader.
    for(const e of entries) {
      let batch=this.#root;
      if(e.prefix) {
        // A printable path can lose bytes. Key the snapshot by the original
        // names and defer choosing its public spelling until the parent is read.
        const prefix=rawKey(e.prefix);
        batch=this.#children.get(prefix)??{path,prefix,items:[],cursor:0};
        this.#children.set(prefix,batch);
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
    if (this.#operations) throw Object.assign(Error("Cannot perform synchronous operation while an asynchronous operation is pending"),
      {code:"ERR_DIR_CONCURRENT_OPERATION"});
  }

  #read(callback:Callback<T|null>, promise:boolean) {
    if (this.#operations) {
      this.#operations.push(() => this.#read(callback,promise));
      return;
    }
    // Reads queued after a close must settle their own callback or Promise.
    if (!this.#entries) return process.nextTick(callback,closed());
    let entry:T|null;
    try {
      if (this.#prepare()) {
        entry=this.#take();
      } else {
        // Only a root refill locks the directory. Keep that lock through the
        // completion callback, then replay deferred operations in call order.
        const deferred:(() => void)[]=[];
        this.#operations=deferred;
        process.nextTick(() => {
          process.nextTick(() => {
            this.#operations=undefined;
            for (const operation of deferred) operation();
          });
          let next:T|null;
          try { next=this.#refill(); }
          catch (error) { callback(error); return; }
          callback(null,next);
        });
        return;
      }
    } catch (error) {
      callback(error);
      return;
    }
    if (promise) callback(null,entry);
    else process.nextTick(callback,null,entry);
  }

  #close(callback:Callback<void>) {
    if (this.#operations) {
      this.#operations.push(() => this.#close(callback));
      return;
    }
    if (!this.#entries) return process.nextTick(callback,closed());
    this.#release();
    process.nextTick(callback,null);
  }

  processReadResult(path:Path,result:readonly (string|Uint8Array|number)[]) {
    this.#append(path,result);
  }
  #append(path:Path,result:readonly (string|Uint8Array|number)[],prefix?:string) {
    if(!this.#entries) throw closed();
    const entries=this.#entries;
    const start=entries.length;
    try {
      for(let i=0;i<result.length;i+=2) {
        const name=result[i],kind=result[i+1];
        if(name===undefined||typeof name==="number"||typeof kind!=="number") throw new TypeError("Invalid directory record");
        const entry=this.#makeEntry(path,name,kind,prefix);
        if(this.#recursive&&prefix!==undefined&&entry.isDirectory()) {
          const key=rawKey(name);
          this.#subdirectories.set(entry,prefix?prefix+"/"+key:key);
        }
        entries.push(entry);
      }
    } catch(error) {
      entries.length=start;
      throw error;
    }
  }
  readSyncRecursive(dirent:T) {
    if(!this.#entries) throw closed();
    if(typeof dirent.parentPath!=="string")throw invalidType("path","string",dirent.parentPath);
    if(typeof dirent.name!=="string")throw invalidType("path","string",dirent.name);
    const path=posix.join(dirent.parentPath,dirent.name);
    const key=this.#subdirectories.get(dirent)??
      (typeof this.#path==="string"?rawKey(posix.relative(this.#path,path)):undefined);
    if(key===undefined)return;
    const batch=this.#children.get(key);
    if(batch) {
      this.#children.delete(key);
      batch.path=path;
      this.#queue.push(batch);
    }
  }
  #fill(batch:Batch) {
    const end=Math.min(batch.items.length,batch.cursor+2*this.#batchSize);
    if(end===batch.cursor) return false;
    const result=batch.items.slice(batch.cursor,end);
    batch.cursor=end;
    this.#append(batch.path,result,batch.prefix);
    return true;
  }
  #prepare() {
    const entries=this.#entries;
    if(!entries) throw closed();
    if(this.#cursor===entries.length) entries.length=this.#cursor=0;
    while(this.#queue.length) {
      const child=this.#queue.shift()!;
      if(this.#fill(child)) this.#queue.push(child);
      if(this.#cursor<entries.length) break;
    }
    return this.#cursor<entries.length;
  }
  #refill() {
    return this.#fill(this.#root) ? this.#take() : null;
  }
  #take() {
    if (!this.#entries) throw closed();
    const entry=this.#entries[this.#cursor++]!;
    if(this.#recursive&&entry.isDirectory()) this.readSyncRecursive(entry);
    return entry;
  }
  #release() {
    this.#entries=undefined;
    this.#root.items.length=this.#queue.length=0;
    this.#children.clear();
  }
  readSync() {
    this.#checkSync();
    return this.#prepare() ? this.#take() : this.#refill();
  }
  read(callback?:Callback<T|null>): Promise<T|null>|void {
    if (arguments.length && !this.#entries) throw closed();
    if (callback === undefined) {
      return new Promise<T|null>((resolve,reject) => {
        if (!this.#entries) return reject(closed());
        this.#read((error,value) => error != null ? reject(error) : resolve(value!),true);
      });
    }
    if (typeof callback !== "function") throw invalidType("callback","function",callback);
    this.#read(callback,false);
  }
  closeSync() {this.#checkSync(); this.#release();}
  close(callback?:Callback<void>): Promise<void>|void {
    if (callback === undefined) {
      return new Promise<void>((resolve,reject) => {
        if (!this.#entries) return reject(closed());
        this.#close(error => error != null ? reject(error) : resolve());
      });
    }
    if (typeof callback !== "function") throw invalidType("callback","function",callback);
    this.#close(callback);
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
