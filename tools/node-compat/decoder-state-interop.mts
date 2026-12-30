// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async executable");
const dir = mkdtempSync(join(tmpdir(),"cavetto-string-decoder-"));
const probe = join(dir,"string-decoder.cjs");
const script = String.raw`{
  const {StringDecoder} = process.getBuiltinModule("string_decoder");
  const report = value => {
    const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
    if (typeof cavettoEmit === "function") {
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
    } else console.log("result="+json);
  };
  function attempt(fn) {
    try { return fn(); } catch (e) { return [e.name,e.code]; }
  }
  function bytes(list) { return Uint8Array.from(list); }
  function describe(d) {
    return [d.encoding,d.lastNeed,d.lastTotal,[...d.lastChar],d.lastChar.length,d.lastChar.byteOffset,d.lastChar.buffer.byteLength,[...new Uint8Array(d.lastChar.buffer)],d.lastChar===d.lastChar];
  }
  (async()=>{
    const utf8 = {};
    {
      const d = new StringDecoder("utf8");
      utf8.initial = describe(d);
      utf8.empty = [d.write(new Uint8Array()),describe(d),d.write(""),describe(d),d.end(),describe(d)];

      const split = [0xE2,0x82,0xAC,0x61,0xF0,0x9F,0x92,0xA9];
      const oneByOne = new StringDecoder("utf8");
      const single = [];
      for (const byte of split) { single.push(oneByOne.write(bytes([byte]))); }
      utf8.oneByOne = [single,oneByOne.end(),describe(oneByOne)];

      const splitDecoder = new StringDecoder("utf8");
      utf8.splitInvalid1 = [splitDecoder.write(bytes([0xE2])),describe(splitDecoder),
        splitDecoder.write(bytes([0x61])),describe(splitDecoder),splitDecoder.end()];
      const splitDecoder2 = new StringDecoder("utf8");
      utf8.splitInvalid2 = [splitDecoder2.write(bytes([0xE2,0x82])),describe(splitDecoder2),
        splitDecoder2.write(bytes([0x61])),describe(splitDecoder2),splitDecoder2.end()];
      const splitDecoder3 = new StringDecoder("utf8");
      utf8.splitInvalid3 = [splitDecoder3.write(bytes([0xE2,0x82])),describe(splitDecoder3),
        splitDecoder3.write(bytes([0xE2])),describe(splitDecoder3),splitDecoder3.end()];
      const splitDecoder4 = new StringDecoder("utf8");
      utf8.splitInvalid4 = [splitDecoder4.write(bytes([0xE2,0x82])),describe(splitDecoder4),
        splitDecoder4.write(bytes([0xE2,0x82,0xAC])),describe(splitDecoder4),splitDecoder4.end()];
      const splitDecoder5 = new StringDecoder("utf8");
      utf8.splitInvalid5 = [splitDecoder5.write(bytes([0xE2,0x82])),describe(splitDecoder5),
        splitDecoder5.write(bytes([0xFF])),describe(splitDecoder5),splitDecoder5.end()];

      const endReset = new StringDecoder("utf8");
      utf8.endReset = [endReset.write(bytes([0xE2])),describe(endReset),endReset.end(),describe(endReset),
        endReset.write(bytes([0x82,0xAC])),describe(endReset),endReset.end(),describe(endReset),
        endReset.write(bytes([0xF0,0x9F])),describe(endReset),endReset.end(bytes([0x92,0xA9])),describe(endReset),
        endReset.write(bytes([0x61])),describe(endReset),endReset.end()];
      const endTwice = new StringDecoder("utf8");
      utf8.endTwice = [endTwice.write(bytes([0xE2,0x82])),endTwice.end(),endTwice.end(),describe(endTwice)];

      const surrogate = new StringDecoder("utf8");
      utf8.surrogate = [surrogate.write(bytes([0xED,0xA0,0x80,0x61])),describe(surrogate),surrogate.end()];
      const overlong = new StringDecoder("utf8");
      utf8.overlong = [overlong.write(bytes([0xC0,0x80,0xF5,0x80,0x80])),describe(overlong),overlong.end()];
      const partialOverlong = new StringDecoder("utf8");
      utf8.partialOverlong = [partialOverlong.write(bytes([0xC0])),describe(partialOverlong),
        partialOverlong.write(bytes([0x80])),describe(partialOverlong),partialOverlong.end()];

      const ascii = new StringDecoder("ascii");
      utf8.ascii = [ascii.write(bytes([0xE2,0x82,0xAC])),ascii.end(),describe(ascii)];
      const latin1 = new StringDecoder("latin1");
      utf8.latin1 = [latin1.write(bytes([0xE2,0x82,0xAC])),latin1.end(),describe(latin1)];
      const binary = new StringDecoder("binary");
      utf8.binary = [binary.encoding,binary.write(bytes([0x41,0x80])),binary.end(),describe(binary)];
    }

    const utf16 = {};
    {
      const d = new StringDecoder("utf16le");
      utf16.initial = describe(d);
      utf16.ascii = [d.write(bytes([0x61])),describe(d),d.write(bytes([0x00])),describe(d),d.end()];
      const odd = new StringDecoder("utf16le");
      utf16.odd = [odd.write(bytes([0x3D])),describe(odd),odd.end()];
      const oddThenAscii = new StringDecoder("utf16le");
      utf16.oddThenAscii = [oddThenAscii.write(bytes([0x3D])),describe(oddThenAscii),
        oddThenAscii.write(bytes([0x61,0x00])),describe(oddThenAscii),oddThenAscii.end()];
      const loneSurrogateEnd = new StringDecoder("utf16le");
      utf16.loneSurrogateEnd = [loneSurrogateEnd.write(bytes([0x3D,0xD8])),describe(loneSurrogateEnd),
        loneSurrogateEnd.end(),describe(loneSurrogateEnd)];
      const surrogateThenEnd = new StringDecoder("utf16le");
      utf16.surrogateThenEnd = [surrogateThenEnd.write(bytes([0x3D,0xD8])),describe(surrogateThenEnd),
        surrogateThenEnd.end(bytes([0x4D,0xDC])),describe(surrogateThenEnd)];
      const surrogateThenNext = new StringDecoder("utf16le");
      utf16.surrogateThenNext = [surrogateThenNext.write(bytes([0x3D,0xD8])),describe(surrogateThenNext),
        surrogateThenNext.write(bytes([0x4D,0xDC])),describe(surrogateThenNext),surrogateThenNext.end()];
      const surrogateThenReset = new StringDecoder("utf16le");
      utf16.surrogateThenReset = [surrogateThenReset.write(bytes([0x3D,0xD8])),describe(surrogateThenReset),
        surrogateThenReset.end(),describe(surrogateThenReset),surrogateThenReset.write(bytes([0x61,0x00])),
        describe(surrogateThenReset),surrogateThenReset.end()];
      const partialUtf8ForUtf16 = new StringDecoder("utf16le");
      utf16.partialUtf8ForUtf16 = [partialUtf8ForUtf16.write(bytes([0xE2,0x82])),describe(partialUtf8ForUtf16),
        partialUtf8ForUtf16.end()];
      const alias = new StringDecoder("ucs2");
      utf16.ucs2 = [alias.encoding,alias.write(bytes([0x3D,0xD8,0x4D,0xDC])),describe(alias),alias.end()];
      const alias2 = new StringDecoder("utf-16le");
      utf16.dashed = [alias2.encoding,alias2.write(bytes([0x61,0x00])),alias2.end()];
    }

    const base64 = {};
    {
      const cases = {};
      for (const [encoding,names] of Object.entries({
        base64:["base64"],base64url:["base64url"],
      })) {
        const rows = cases[encoding] = {};
        for (const name of names) {
          const row = [];
          for (const count of [0,1,2,3,4,5]) {
            const input = bytes(Array.from({length:count},(_,i)=>0xA0+i));
            const whole = new StringDecoder(name);
            const byOne = new StringDecoder(name);
            const pieces = [];
            for (const byte of input) pieces.push(byOne.write(bytes([byte])));
            row.push([count,input.length,whole.write(input),whole.lastNeed,whole.lastTotal,
              whole.end(),byOne.encoding,pieces,byOne.end()]);
          }
          rows[name] = row;
        }
        const reset = new StringDecoder(encoding);
        rows.reset = [reset.write(bytes([0x61])),describe(reset),reset.end(),describe(reset),
          reset.write(bytes([0x61,0x61])),describe(reset),reset.end()];
      }
      base64.cases = cases;
      base64.aliases = [
        new StringDecoder().encoding,
        new StringDecoder("").encoding,
        new StringDecoder(null).encoding,
        new StringDecoder(undefined).encoding,
        new StringDecoder("UTF-8").encoding,
        new StringDecoder("BASE64URL").encoding,
        new StringDecoder("UCS-2").encoding,
        new StringDecoder("utf-16le").encoding,
        new StringDecoder("binary").encoding,
        new StringDecoder("HEX").encoding,
        new StringDecoder("ascii").encoding,
      ];
    }

    const hex = {};
    {
      const d = new StringDecoder("hex");
      hex.whole = [d.write(bytes([0x01,0xAB,0xCD])),describe(d),d.end()];
      const odd = new StringDecoder("hex");
      hex.odd = [odd.write(bytes([0x01,0xAB,0xCD])),describe(odd),odd.write(bytes([0xEF])),describe(odd),odd.end()];
      const oddEnd = new StringDecoder("hex");
      hex.oddEnd = [oddEnd.write(bytes([0x01,0xAB,0xCD])),describe(oddEnd),oddEnd.end()];
    }

    const views = {};
    {
      const buffer = new ArrayBuffer(12);
      const all = new Uint8Array(buffer);
      all.set([0x61,0x62,0x63,0xE2,0x82,0xAC,0x64,0x65,0x66,0x67,0x68,0x69]);
      const tests = {
        typed: new Uint8Array(buffer,3,4),
        dataView: new DataView(buffer,3,4),
        int8: new Int8Array(buffer,3,4),
        uint16: new Uint16Array(buffer,2,4),
        uint32: new Uint32Array(buffer,4,2),
        float64: new Float64Array(buffer,0,1),
        offsetEnd: new Uint8Array(buffer,9,2),
        zeroLength: new Uint8Array(buffer,5,0),
        zeroDataView: new DataView(buffer,5,0),
      };
      for (const [key,view] of Object.entries(tests)) {
        const d = new StringDecoder("utf8");
        views[key] = [view.byteOffset,view.byteLength,d.write(view),describe(d),d.end(),describe(d)];
      }
      const dataViewDecoder = new StringDecoder("utf8");
      views.dataViewSteps = [dataViewDecoder.write(new DataView(buffer,3,1)),describe(dataViewDecoder),
        dataViewDecoder.write(new DataView(buffer,4,2)),describe(dataViewDecoder),
        dataViewDecoder.write(new DataView(buffer,0,1)),describe(dataViewDecoder),
        dataViewDecoder.end(),describe(dataViewDecoder)];
      const sharedBuffer = new Uint8Array(buffer,1,2);
      sharedBuffer[0] = 0xE2;
      sharedBuffer[1] = 0x82;
      const afterMutation = new StringDecoder("utf8");
      views.mutation = [afterMutation.write(new DataView(buffer,1,2)),describe(afterMutation)];
      sharedBuffer[0] = 0xAC;
      views.mutation.push(afterMutation.write(new DataView(buffer,1,1)),describe(afterMutation),afterMutation.end());
    }

    const inputs = {};
    {
      const calls = [];
      class Decorated extends StringDecoder {
        write(input) {
          calls.push([typeof input, this.lastNeed]);
          return "<" + super.write(input) + ">";
        }
      }
      const custom = new Decorated("utf8");
      inputs.overrides = [
        custom.end(bytes([0xE2])), custom.end(), custom.write(bytes([0xE2])),
        custom.text(bytes([0x31,0x32]), 1), custom.text("ab", 1), calls,
      ];
      const strings = new StringDecoder("utf8");
      inputs.strings = [strings.write("a\u00E9\u20AC"),describe(strings),strings.write(""),strings.end("b\uD83D"),describe(strings)];
      const stringEnd = new StringDecoder("utf8");
      inputs.stringEnd = [stringEnd.write("hello\uD800"),describe(stringEnd),stringEnd.end(),describe(stringEnd),
        stringEnd.end("again\uD800"),describe(stringEnd)];
      inputs.invalid = {
        number: attempt(()=>new StringDecoder("utf8").write(1)),
        null: attempt(()=>new StringDecoder("utf8").write(null)),
        undefined: attempt(()=>new StringDecoder("utf8").write(undefined)),
        object: attempt(()=>new StringDecoder("utf8").write({})),
        boolean: attempt(()=>new StringDecoder("utf8").write(true)),
        array: attempt(()=>new StringDecoder("utf8").write([1,2])),
        arrayBuffer: attempt(()=>new StringDecoder("utf8").write(new ArrayBuffer(4))),
        symbol: attempt(()=>new StringDecoder("utf8").write(Symbol("x"))),
        function: attempt(()=>new StringDecoder("utf8").write(()=>{})),
        stringObject: attempt(()=>new StringDecoder("utf8").write(new String("x"))),
        endNumber: attempt(()=>new StringDecoder("utf8").end(5)),
        endNull: attempt(()=>new StringDecoder("utf8").end(null)),
        endArrayBuffer: attempt(()=>new StringDecoder("utf8").end(new ArrayBuffer(2))),
        textNumber: attempt(()=>new StringDecoder("utf8").text(new Uint8Array([1,2]),"0")),
        textMissingOffset: attempt(()=>new StringDecoder("utf8").text(new Uint8Array([1,2]))),
      };
      const unknown = {};
      for (const name of ["base64-url","gbk","UTF8-","utf-8-","utf9","utf-16","utf16","ucs-4","base-64","base64-","utf16-be","utf-32le",1,0,true,{},Symbol("x")]) {
        const key = typeof name === "symbol" ? "symbol:"+String(name) : String(name)+":"+typeof name;
        unknown[key] = attempt(()=>new StringDecoder(name));
      }
      inputs.unknown = unknown;
      const aliasProbe = new StringDecoder("UTF-16LE");
      inputs.uppercaseAlias = [aliasProbe.encoding,aliasProbe.write(bytes([0x61,0x00])),aliasProbe.end()];
      const sameOriginal = {encoding:"utf16le"};
      inputs.originalObject = [typeof new StringDecoder("utf8").encoding, new StringDecoder("utf8").encoding];
    }

    const state = {};
    {
      const d = new StringDecoder("utf8");
      const before = describe(d);
      const writes = [];
      for (const chunk of [bytes([0xF0]),bytes([0x9F]),bytes([0x92]),bytes([0xA9]),bytes([0xE2]),bytes([0x82])]) {
        writes.push([chunk.length,d.write(chunk),describe(d)]);
      }
      const last = d.lastChar;
      const lastNeed = d.lastNeed;
      const lastTotal = d.lastTotal;
      writes.push([d.end(),describe(d),lastNeed,lastTotal,[...last],[...d.lastChar]]);
      state.sequence = [before,writes];
      const badThis = attempt(()=>StringDecoder.prototype.write.call({},bytes([0x61])));
      state.invalidThis = badThis;
      const badDescriptor = attempt(()=>StringDecoder.prototype.write.call(undefined,"x"));
      state.invalidCall = badDescriptor;
      const descriptorAccess = () => {
        const holder = {};
        Object.defineProperty(holder,"lastNeed",{get: Object.getOwnPropertyDescriptor(StringDecoder.prototype,"lastNeed").get});
        return holder.lastNeed;
      };
      state.descriptorInvalid = attempt(descriptorAccess);
      const protoKeys = Object.getOwnPropertyNames(StringDecoder.prototype)
        .sort().map(key=>[key,typeof Object.getOwnPropertyDescriptor(StringDecoder.prototype,key).value]);
      state.prototype = protoKeys;
      const instance = new StringDecoder("utf8");
      state.instanceKeys = [Object.keys(instance).sort(),typeof instance.encoding,instance.encoding];
      state.name = StringDecoder.name;
      state.length = StringDecoder.length;
      const proxy = new Proxy({}, {});
      state.proxy = attempt(()=>StringDecoder.call(proxy,"utf8"));
      const reused = {};
      const firstCall = attempt(()=>StringDecoder.call(reused,"utf8"));
      const secondCall = attempt(()=>StringDecoder.call(reused,"utf16le"));
      state.reused = [firstCall,secondCall,reused.encoding];
      const textDecoder = new StringDecoder("utf8");
      textDecoder.write(bytes([0xE2]));
      const textInput = bytes([0x82,0xAC,0x61]);
      state.text = [textDecoder.text(textInput,0),describe(textDecoder),textDecoder.end()];
    }

    const ordering = {};
    {
      const d = new StringDecoder("utf8");
      ordering.steps = [
        d.write(bytes([0xE2])),
        d.write(bytes([0x82])),
        d.write(bytes([0xAC])),
        d.write(bytes([0xF0,0x9F,0x92,0xA9])),
        d.write(bytes([0x61,0xE2,0x82])),
        d.end(),
        d.write(bytes([0xAC])),
        d.end(),
      ];
      ordering.boundaries = [];
      for (const split of [1,2,3,4,5,6,7]) {
        const payload = bytes([0x41,0xE2,0x82,0xAC,0xF0,0x9F,0x92,0xA9,0x42]);
        const decoder = new StringDecoder("utf8");
        const first = decoder.write(payload.subarray(0,split));
        const mid = describe(decoder);
        const second = decoder.write(payload.subarray(split));
        const mid2 = describe(decoder);
        const added = decoder.end();
        ordering.boundaries.push([split,first,mid,second,mid2,added]);
      }
      const combined = new StringDecoder("utf8");
      ordering.compare = [
        combined.write(bytes([0x41,0xE2,0x82,0xAC,0xF0,0x9F,0x92,0xA9,0x42])),
        combined.end(),
      ];
    }

    report({status:"PASS",utf8,utf16,base64,hex,views,inputs,state,ordering});
  })().catch(e=>report({status:"FAIL",error:String(e),stack:e.stack}));
}`;
type Packet = {status:string, utf8:unknown, utf16:unknown, base64:unknown, hex:unknown, views:unknown,
  inputs:unknown, state:unknown, ordering:unknown};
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
  console.log(JSON.stringify({status:actual.status,groups:["utf8","utf16","base64","hex","views","inputs","state","ordering"]}));
} finally { rmSync(dir,{recursive:true,force:true}); }
