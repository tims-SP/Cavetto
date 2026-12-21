// Exercise the actual static WASI JS realm and its bounded stdin/stdout
// channel. The in-memory page stand-in never runs application JavaScript.
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {runWasi} from "../../platforms/web/cavetto-wasi.js";

const wasm = await WebAssembly.compile(readFileSync(process.argv[2]));
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const source = `
  const call = globalThis.__cavettoCapabilityCall;
  const put = (key, value) => call("storage.app", "set", JSON.stringify({key,value}));
  const startup = call ? put("k", "cannot commit") : null;
  globalThis.__cavettoReceive = input => {
    if (!input) return JSON.stringify({bridge:typeof call, log:typeof __cavettoLog, startup});
    return JSON.stringify(call(input.id ?? "storage.app",input.action,JSON.stringify(input)));
  };
`;
const scope = {id:"org.example.notes", installation:"local-A", generation:21,
  publisher:sha("fixture publisher"), digest:sha("fixture release")};
const manifest = {artifact_id:scope.id, artifact_digest:sha(source), version:1,
  build_profile:"release", artifact_format:"source_js", framework:"solid",
  code_revision:"rev-" + sha(source).slice(0,12), capabilities:["storage.app"]};
const grant = {scope,version:1,source_digest:sha(source),granted:true};
const get = {action:"get", key:"k"};
const put = {action:"set", key:"k", value:"记事", caller:"forged", path:"../x",
  picked_path:"x", installation:"other", generation:0};
const denied = result => assert.equal(result.status, "denied");
const rows = new Map();

async function run({storage=grant, release=manifest, inputs=[], respond, bootSource=source}) {
  const boot = {source:bootSource, manifest:JSON.stringify(release), storage};
  const lines = [boot, ...inputs.map(message => ({message}))];
  const calls = [], replies = [];
  let partial = "", error = "";
  const input = () => lines.length ? new TextEncoder().encode(JSON.stringify(lines.shift())+"\n") :
    new Uint8Array();
  const write = (fd, text) => {
    if (fd === 2) { error += text; return; }
    partial += text;
    while (partial.includes("\n")) {
      const end = partial.indexOf("\n");
      const frame = JSON.parse(partial.slice(0,end));
      partial = partial.slice(end+1);
      if (!frame.capability) {
        if (frame.reply) replies.push(JSON.parse(frame.reply));
        continue;
      }
      const c = frame.capability;
      calls.push(c);
      assert.equal(c.id,"storage.app");
      assert.deepEqual(c.scope,storage.scope);
      assert.equal(c.sequence,calls.length);
      assert.deepEqual(Object.keys(c.args).sort(),c.action === "get" ? ["key"] : ["key","value"]);
      const {scope,sequence,args:{key,value}} = c;
      const row = JSON.stringify([scope.publisher,scope.id,scope.installation,key]);
      let result;
      if (respond) {
        lines.unshift({capabilityReply:respond(c)});
        continue;
      }
      if (c.action === "set") {
        rows.set(row,value);
        result = {key,ok:true};
      } else {
        result = {key,value:rows.get(row) ?? null};
      }
      lines.unshift({capabilityReply:{scope,sequence,result:{...result,internal:"must not escape"}}});
    }
  };
  try { await runWasi(wasm,input,write); }
  catch (e) { if (!error.includes("Error:") || e.message !== "WASI exit 1") throw e; }
  return {error,calls,replies};
}

const normal = await run({inputs:[null,put,get]});
assert.equal(normal.error,"");
assert.equal(normal.replies[0].bridge,"function");
assert.equal(normal.replies[0].log,"undefined");
denied(normal.replies[0].startup);
assert.equal(normal.calls.length,2);
assert.deepEqual(normal.replies.slice(1),[{key:"k",ok:true},{key:"k",value:"记事"}]);
const off = await run({storage:null,inputs:[null]});
assert.deepEqual(off.replies,[{bridge:"undefined",log:"undefined",startup:null}]);
const altered = await run({bootSource:source + " ",inputs:[put]});
assert.ok(altered.error && !altered.calls.length && !altered.replies.length);
for (const override of [{granted:false},{scope:{...scope,id:"org.other.app"}},
  {scope:{...scope,generation:0}},{scope:{...scope,installation:"../bad"}},
  {source_digest:sha("other")},{version:2},{extra:"ignored?"}]) {
  const r = await run({storage:{...grant,...override},inputs:[put]});
  assert.ok(r.error && !r.calls.length && !r.replies.length);
}
for (const override of [{capabilities:[]},{build_profile:"debug"},{capabilities:["storage.app","storage.app"]}]) {
  const r = await run({release:{...manifest,...override},inputs:[put]});
  assert.ok(r.error && !r.calls.length && !r.replies.length);
}
for (const [installation,expected] of [["local-B",null],["local-A","记事"]]) {
  const r = await run({storage:{...grant,scope:{...scope,installation,generation:22}},inputs:[get]});
  assert.deepEqual(r.replies,[{key:"k",value:expected}]);
}
const invalid = await run({inputs:[{...get,id:"os.health"},{action:"clear"}, {...get,key:"记".repeat(86)},
  {...put,value:"a".repeat(65536)},{...get,id:"storage.app.files"}]});
assert.equal(invalid.calls.length,0);
assert.equal(invalid.replies.length,5);
invalid.replies.forEach(denied);
for (const override of [{scope:{...scope,generation:20}}, {scope:{...scope,id:"org.example.other"}},
  {scope:{...scope,installation:"local-B"}}, {sequence:0},
  {scope:{...scope,publisher:sha("other")}}, {scope:{...scope,digest:sha("obsolete")}}, {result:{status:"denied"}},
  {result:{key:"wrong",value:"leak"}}]) {
  const r = await run({inputs:[get,put], respond:c => ({scope, sequence:c.sequence,
    result:{key:"k", value:"leak"}, ...override})});
  assert.equal(r.calls.length,1);
  assert.equal(r.replies.length,2);
  r.replies.forEach(denied);
}
const expired = await run({inputs:[get,put],respond:c => ({scope,sequence:c.sequence,
  result:{status:"expired"}})});
assert.equal(expired.calls.length,1);
assert.equal(expired.replies.length,2);
expired.replies.forEach(denied);
console.log("PASS static WASI: scoped get/set, no grant, no boot writes, revocation, stale generation, isolation");
