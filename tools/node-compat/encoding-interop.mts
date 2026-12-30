// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable) throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-encoding-"));
const probe = join(dir,"encoding.cjs");
const script = String.raw`{
  const {StringDecoder} = process.getBuiltinModule("string_decoder");
  const {MessageChannel,receiveMessageOnPort} = process.getBuiltinModule("worker_threads");
  const report = value => {
    // UTF-16 slices can end on a lone surrogate. Carry that JSON as text across the Rust boundary.
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  function attempt(fn) {
    try { return fn(); } catch (e) { return [e.name,e.code]; }
  }
  async function convert(stream, chunks) {
    const writer = stream.writable.getWriter();
    const reader = stream.readable.getReader();
    const send = (async()=>{
      for (const chunk of chunks) await writer.write(chunk);
      await writer.close();
    })();
    const result = [];
    for (;;) {
      const {done,value} = await reader.read();
      if (done) break;
      result.push(typeof value === "string" ? value : [...value]);
    }
    await send;
    return result;
  }
  (async()=>{
    const codecs = {};
    for (const [key,text] of Object.entries({ascii:"éŋ",latin1:"ĀÅ",utf8:"a😀\ud800",ucs2:"ŋ😀",
        base64:"/xM=",base64url:"_xM",hex:"ff01ag"})) {
      const rows = codecs[key] = [];
      for (const length of [0,1,2,3,4,5,8,9,NaN,null]) {
        const b = Buffer.alloc(9,0x30);
        rows.push([attempt(()=>b[key+"Write"](text,1,length)),b.toString("hex"),attempt(()=>b[key+"Slice"](1,length))]);
      }
    }
    const state = {};
    for (const name of ["utf8","utf16le","base64url"]) {
      const d = new StringDecoder(name);
      const steps = state[name] = [];
      for (const b of [240,159,152,128,225,128,101]) {
        const part = d.write(Uint8Array.of(b));
        steps.push([part,d.lastNeed,d.lastTotal,[...d.lastChar.slice(0,d.lastTotal-d.lastNeed)]]);
      }
      steps.push(d.end());
    }
    const descriptors = {decoder:StringDecoder.name,blob:Blob.name};
    for (const [type,key] of [[TextEncoder,"encoding"],[TextDecoder,"fatal"],[TextEncoderStream,"readable"],
        [TextDecoderStream,"writable"],[File,"name"],[File,"lastModified"]]) {
      const prop = Object.getOwnPropertyDescriptor(type.prototype,key);
      descriptors[type.name+"."+key] = [typeof prop.get,prop.enumerable,prop.configurable];
    }
    const file = structuredClone(new File(["€"],"x\ud800",{type:"TEXT/PLAIN",lastModified:7}));
    // Convert string parts independently, leaving bytes and embedded Blobs untouched.
    const parts = ["a\rb\r\nc\nd\r", "\ne", Uint8Array.of(13,10), new Blob(["f\r\n"])];
    const lines = [];
    for (const options of [{}, {endings:"transparent"}, {endings:"native"}]) {
      for (const value of [new Blob(parts,options),new File(parts,"notes.txt",options)]) {
        lines.push([...await value.bytes()]);
      }
    }
    lines.push(attempt(()=>new Blob([],{endings:"lf"})),attempt(()=>new File([],"notes.txt",{endings:null})));
    // Both constructors convert text parts before validating the options
    // dictionary. The File timestamp is read and converted before its name.
    for (const make of [(parts, opts) => new Blob(parts,opts), (parts, opts) => new File(parts,"x",opts)]) {
      for (const opts of [null, "", 1, true, [], () => {}, {type:null}, {type:Symbol()}]) {
        lines.push(attempt(() => make(["x"],opts).type));
      }
      lines.push(attempt(() => make([Symbol()],{endings:"bad"})));
    }
    // Read iterator methods once, reject malformed results and preserve
    // user exceptions without closing the iterator on conversion failure.
    for (const mode of ["valid","invalid","throw","convert"]) {
      const trace = [], failure = new Error("part");
      let index = 0;
      const iterator = {
        get next() {
          trace.push("next");
          return () => {
            if (index++) return {done:true};
            if (mode === "invalid") return null;
            if (mode === "throw") throw failure;
            return {value:mode === "convert" ? {toString() { throw failure; }} : "ok"};
          };
        },
        return() { trace.push("return"); return {}; },
      };
      const source = {get [Symbol.iterator]() { trace.push("iterator"); return () => iterator; }};
      try { trace.push(new File(source,"x").size); }
      catch (error) { trace.push(error === failure,error.name,error.code); }
      lines.push(trace);
    }
    // Snapshot shared bytes. A text part need not allow prototype inspection.
    const shared = new SharedArrayBuffer(3);
    const contents = new Uint8Array(shared);
    contents.set([65,66,67]);
    const plain = new Proxy({toString() { return "!"; }}, {
      getPrototypeOf() { throw new RangeError("prototype"); },
    });
    const snapshots = [new Blob([shared,plain]), new File([shared,plain],"x")];
    contents.fill(0);
    for (const copy of snapshots) lines.push([copy.size,await copy.text()]);
    lines.push(attempt(()=>new Blob([new SharedArrayBuffer(0)]).size), new Blob([new ArrayBuffer(0)]).size);
    class Raw extends ArrayBuffer {
      get byteLength() { return 0; }
      slice(start,end) { lines.push([start,end]); return super.slice(start,end); }
    }
    const raw = new Raw(2);
    new Uint8Array(raw).set([65,66]);
    lines.push(await new Blob([raw]).text());
    for (const BufferType of [ArrayBuffer,SharedArrayBuffer]) {
      const growing = new BufferType(3,{maxByteLength:6});
      const view = new Uint8Array(growing);
      view.set([65,66,67]);
      Object.defineProperty(growing,"slice",{get() {
        if (BufferType === ArrayBuffer) growing.resize(5);
        else growing.grow(5);
        return BufferType.prototype.slice;
      }});
      Object.defineProperty(growing,"constructor",{value:{get [Symbol.species]() {
        lines.push("species");
        view[1] = 88;
        return BufferType;
      }}});
      const copy = new File([growing],"x");
      view.fill(0);
      lines.push([copy.size,await copy.text()]);
    }
    const empty = new SharedArrayBuffer(0);
    Object.defineProperty(empty,"growable",{get() { throw new RangeError("shadow"); }});
    lines.push(attempt(() => new Blob([empty]).size));
    // Blob parts use the public view range. Byte validators use intrinsic
    // getters instead. Trace the reads even when the bytes are identical.
    for (const View of [Uint8Array,DataView]) {
      const view = new View(Uint8Array.of(48,65,66,48).buffer,1,2);
      for (const key of ["buffer","byteOffset","byteLength"]) {
        const value = view[key];
        Object.defineProperty(view,key,{get() { lines.push(key); return value; }});
      }
      lines.push(await new Blob([view]).text());
    }
    // Returned buffers stay attached until every part has been sliced.
    for (const fail of [true,false]) {
      const owned = Uint8Array.of(65).buffer;
      owned.slice = () => owned;
      const other = Uint8Array.of(66).buffer;
      other.slice = () => {
        lines.push(owned.detached);
        if (fail) throw new RangeError("later part");
        return other;
      };
      try {
        const copy = new Blob([owned,other],{type:{toString() {
          lines.push(owned.detached,other.detached);
          return "text/plain";
        }}});
        lines.push(await copy.text());
      } catch (error) { lines.push(error.name,owned.detached,other.detached); }
    }
    // A slice crossing the chunk boundary must retain the same private
    // bytes after subsequent reads and writes to the caller's views.
    const block = new Uint8Array(new SharedArrayBuffer(65540));
    block.fill(65);
    block.set([66,67,68],65535);
    const frame = new Blob(["!",block.subarray(1,65539),"?"]);
    const tail = frame.slice(65534);
    block.fill(0);
    lines.push([...(await frame.bytes()).slice(65534)]);
    (await tail.bytes()).fill(0);
    lines.push([tail.size,await tail.text(),await tail.slice(1,4).text()]);
    const order = [];
    function observed(key,value) {
      return {toString() { order.push(key); return value; }};
    }
    const ordered = new File([observed("part","a\rb")],observed("name","x"),{
      get endings() { order.push("get endings"); return observed("endings","native"); },
      get type() { order.push("get type"); return observed("type","TEXT/PLAIN"); },
      get lastModified() { order.push("get time"); return observed("time","7"); },
    });
    lines.push([order,ordered.name,ordered.lastModified,ordered.type,[...await ordered.bytes()]]);
    const encoded = await convert(new TextEncoderStream(),["a\ud83d","\ude00","\ud800"]);
    const decoded = await convert(new TextDecoderStream(),[Uint8Array.of(239),Uint8Array.of(187,191,226),Uint8Array.of(130,172)]);
    const {port1,port2} = new MessageChannel();
    const bytes = Uint8Array.of(1,2,3);
    port1.postMessage(bytes.buffer,[bytes.buffer]);
    const moved = [...new Uint8Array(receiveMessageOnPort(port2).message)];
    port1.close();
    port2.close();
    const buffer = new ArrayBuffer(4);
    const duplicate = attempt(()=>structuredClone(buffer,{transfer:[buffer,buffer]}));
    const afterError = buffer.byteLength;
    const view = new Uint8Array(buffer,1,2);
    const detached = new DataView(buffer,1,2);
    view[1] = 23;
    const copy = structuredClone({view,buffer},{transfer:[buffer]});
    const transfer = [bytes.length,moved,duplicate,afterError,buffer.byteLength,copy.view.byteOffset,
      copy.view.buffer===copy.buffer,[...copy.view]];
    // Node 24 decodes the actual UTF-8 view in one shot, but uses its
    // exposed range when streaming. Empty chunks must not flush a prefix.
    class Slice extends Uint8Array { get byteLength() { return 0; } }
    class Block extends DataView { get byteLength() { return 0; } }
    const body = Uint8Array.of(0x58,0xe2,0x82,0xac,0x59).buffer;
    const decodedRange = new TextDecoder().decode(new Slice(body,1,3));
    const describe = e=>[e.name,e.code,e.message];
    const invalid = ["utf-8","utf-16le","latin1"].map(label=>{
      try { return new TextDecoder(label).decode(null); } catch (e) { return describe(e); }
    });
    const stream = new TextDecoderStream();
    const writer = stream.writable.getWriter();
    const reader = stream.readable.getReader();
    const rejected = await Promise.all([writer.write(undefined).then(()=>writer.close()),reader.read()]
      .map(p=>p.then(()=>null,describe)));
    const streamedRange = await convert(new TextDecoderStream(),[new Slice(body,1,1),new Block(body,2,2)]);
    class Prefix extends Uint8Array { get byteLength() { return 1; } }
    const singleByte = ["windows-1252","ascii","latin1"].map(label=>{
      const decoder = new TextDecoder(label);
      const options = {get stream() { throw Error("unexpected stream read"); }};
      const bytes = Uint8Array.of(0x58,0x80,0x41,0x59).buffer;
      return [decoder.encoding,decoder.decode(new Prefix(bytes,1,2),options),
        decoder.decode(new Block(bytes,1,2),{stream:true}),decoder.decode(new DataView(bytes,1,2))];
    });
    const continuedRange = await convert(new TextDecoderStream(),[
      new Prefix(body,1,3),new Block(body,1,1),new DataView(body,2,2),
    ]);
    // A final decode still uses the streaming range if the previous
    // call left a valid partial character, including a split BOM.
    const finalRanges = [];
    for (const fatal of [false,true]) {
      for (const View of [Uint8Array,DataView]) {
        class End extends View { get byteLength() { return 2; } }
        for (const [head,tail] of [
          [[65,0xe2],[0x82,0xac,65]], [[0xf0,0x9f],[0x98,0x80,65]],
          [[0xef],[0xbb,0xbf,65]], [[0xed,0xa0],[66,67,65]], [[65],[66,67,65]],
        ]) {
          const d = new TextDecoder("utf8",{fatal});
          finalRanges.push([attempt(()=>d.decode(Uint8Array.from(head),{stream:true})),
            d.decode(new Uint8Array(),{stream:true}),
            attempt(()=>d.decode(new End(Uint8Array.from(tail).buffer))),
            d.decode(new End(Uint8Array.of(66,67,68).buffer))]);
        }
      }
    }
    // A rejected final call can reset BOM handling without discarding
    // the split code point. A rejected streaming call keeps both states.
    const bom = [0xef,0xbb,0xbf];
    const initialText = [];
    for (const ignoreBOM of [false,true]) {
      for (const stream of [false,true]) {
        const d = new TextDecoder("utf8",{ignoreBOM});
        initialText.push([d.ignoreBOM,d.decode(Uint8Array.of(65,0xef),{stream:true}),
          attempt(()=>d.decode(null,{stream})),d.decode(Uint8Array.of(0xbb,0xbf,...bom))]);
      }
      for (const [first,last] of [
        [[0xef],[0xbb,0xbf]], [[0xf0,0x9f],[0x98,0x80]], [[0xe0],[0x80]],
      ]) {
        const d = new TextDecoder("utf-8",{ignoreBOM});
        initialText.push([d.decode(Uint8Array.from(first),{stream:true}),
          d.decode(Uint8Array.of(...last,...bom,...bom),{stream:true}),d.decode(Uint8Array.from(bom))]);
      }
    }
    const detachedText = await convert(new TextDecoderStream(),[
      Uint8Array.of(0xe2),detached,Uint8Array.of(0x82,0xac),
    ]);
    // Only a normal close flushes an unfinished character. Cancel and
    // abort must settle the pending read without emitting a replacement.
    for (const action of ["close","cancel","abort"]) {
      const stream = new TextDecoderStream();
      const writer = stream.writable.getWriter(), reader = stream.readable.getReader();
      const reason = new Error("stop");
      const pending = reader.read().then(({done,value}) => [done,value],e => [e===reason]);
      await writer.write(Uint8Array.of(0xe2));
      if (action === "cancel") await reader.cancel(reason);
      else if (action === "abort") await writer.abort(reason);
      else await writer.close();
      lines.push([action,await pending]);
    }
    const alias = Buffer.prototype.writeBigUint64LE===Buffer.prototype.writeBigUInt64LE;
    report({status:"PASS",codecs,state,descriptors,file:[file.name,file.lastModified,file.type,await file.text()],
      lines,encoded,decoded,transfer,detachedText,decodedRange,invalid,rejected,singleByte,streamedRange,continuedRange,finalRanges,initialText,alias});
  })().catch(e=>report({status:"FAIL",error:String(e),stack:e.stack}));
}`;
type Packet = {status:string, codecs:Record<string,unknown>};
function run(cmd:string, args:string[]) {
  const r = spawnSync(cmd, args, {cwd:dir, encoding:"utf8", timeout:15000,
    env:{...process.env, BENCH_DENY:"1", BENCH_APP_FILES:"1"}});
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status === 0 && output, r.error?.message ?? (r.stdout+r.stderr).slice(0,1200));
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", output.slice(0,600));
  return packet;
}
try {
  writeFileSync(probe,script);
  const ref = run(process.execPath,[probe]);
  const actual = run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:actual.status,codecs:Object.keys(actual.codecs)}));
} finally { rmSync(dir,{recursive:true,force:true}); }
