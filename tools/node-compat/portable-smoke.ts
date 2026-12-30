// Spec: docs/specs/node-compat.md
// Bundled by the same builtin resolver as ordinary apps. Also runnable under Node.
import assert from "node:assert/strict";
import {asyncWrapProviders, AsyncResource, createHook, executionAsyncId, executionAsyncResource, triggerAsyncId} from "node:async_hooks";
import {isAscii, isUtf8, Blob} from "node:buffer";
import {channel, tracingChannel} from "node:diagnostics_channel";
import {PassThrough, Readable, Writable} from "node:stream";
import {ReadableStream} from "node:stream/web";
import {json, text} from "node:stream/consumers";
import {setInterval, setTimeout, setImmediate, scheduler} from "node:timers/promises";
import {isUint8Array} from "node:util/types";
import path from "node:path";
import posix from "node:path/posix";
import win32 from "node:path/win32";

import {domainToASCII, domainToUnicode, pathToFileURL, fileURLToPath, urlToHttpOptions} from "node:url";
import {toASCII} from "node:punycode";
import {isatty, ReadStream} from "node:tty";
import {createTracing, getEnabledCategories} from "node:trace_events";
import {KeyObject, verify, createCipheriv, createDecipheriv, createHash, getCipherInfo, X509Certificate, hash, webcrypto, generateKeySync, generateKey} from "node:crypto";
import {Console} from "node:console";
import {EventEmitter, once, on} from "node:events";
import {createInterface} from "node:readline";
import {Readline, createInterface as promisedReader} from "node:readline/promises";
import {performance, PerformanceObserver} from "node:perf_hooks";
import {test} from "node:test";
import {dot} from "node:test/reporters";

declare const portableCerts: [string, string];
declare const cavettoEmit: ((batch: string) => void) | undefined;
const native = typeof cavettoEmit === "function";
function report(result: object) {
  const output = JSON.stringify(result);
  if (typeof cavettoEmit === "function") cavettoEmit(JSON.stringify([["text", 2, output]]));
  else console.log(output);
}
if (typeof cavettoEmit === "function") {
  cavettoEmit(JSON.stringify([["create", 1, "fragment", "", ""], ["create", 2, "text", "", "pending"], ["insert", 1, 2, null]]));
}

async function scheduled() {
  const order: string[] = [];
  queueMicrotask(() => {
    order.push("job");
    process.nextTick(() => order.push("late"));
  });
  process.nextTick(() => {
    order.push("tick");
    process.nextTick(() => order.push("nested"));
  });
  const cancelled = globalThis.setTimeout(() => order.push("cancelled"), 1000);
  assert.equal(cancelled.unref().hasRef(), false);
  assert.equal(cancelled.ref().hasRef(), true);
  clearTimeout(+cancelled.refresh());
  await setImmediate();
  assert.deepEqual(order, ["tick", "nested", "job", "late"]);
  const abort = new AbortController();
  const pending = setTimeout(1000, "bad", {signal: abort.signal});
  abort.abort();
  await assert.rejects(pending, {name: "AbortError", code: "ABORT_ERR"});
  const interval = setInterval(1, "interval");
  assert.equal((await interval.next()).value, "interval");
  await interval.return?.();
  await scheduler.wait(1);
  await scheduler.yield();
  assert.equal(process.getBuiltinModule("node:path"), path);
  let count = 0;
  process.once("portable-test", () => { count += 1; });
  Reflect.apply(process.emit, process, ["portable-test"]);
  Reflect.apply(process.emit, process, ["portable-test"]);
  assert.equal(count, 1);
}

async function streams() {
  const large = "\ufeff" + "跨分块🌍".repeat(8192);
  const encoded = Buffer.from(large + "\ud800");
  assert.equal(encoded.toString(), large + "\ufffd");
  assert.equal(encoded.toString("utf8", 3, 6), "跨");
  const data = Buffer.from("你好");
  assert.equal(isUtf8(data), true);
  assert.equal(isAscii(data), false);
  assert.equal(isUint8Array(data), true);
  assert.equal(await text(Readable.from([data.subarray(0, 2), data.subarray(2)])), "你好");
  const input = new ReadableStream({
    start(controller) {
      controller.enqueue(Buffer.from('{"hello":42}'));
      controller.close();
    },
  });
  assert.deepEqual(await json(Readable.fromWeb(input)), {hello: 42});
  const blob = new Blob([data]);
  data.fill(0);
  assert.equal(await text(blob.stream()), "你好");
  const split = new Blob([Buffer.from([0xe4]),Buffer.from([0xbd,0xa0])]);
  const strings = (split as Blob & {textStream(): AsyncIterable<string>}).textStream();
  let decoded = "";
  for await (const piece of strings) decoded += piece;
  assert.equal(decoded,"你");
  assert.equal(await text(Readable.toWeb(Readable.from(["web"]))), "web");
  const output: string[] = [];
  const writer = Writable.toWeb(new Writable({
    write(chunk, _encoding, done) { output.push(String(chunk)); done(); },
  })).getWriter();
  await writer.write(Buffer.from("ok"));
  await writer.close();
  assert.deepEqual(output, ["ok"]);
}

async function instrumentation() {
  let id = 0;
  const steps: string[] = [];
  const hook = createHook({
    init(current, type) {
      if (type === "portable") {
        id = current;
        steps.push("init");
      }
    },
    before(current) { if (current === id) steps.push("before"); },
    after(current) { if (current === id) steps.push("after"); },
    destroy(current) { if (current === id) steps.push("destroy"); },
  }).enable();
  assert.equal(Object.getPrototypeOf(asyncWrapProviders),null);
  assert.ok(Object.isFrozen(asyncWrapProviders));
  assert.equal(asyncWrapProviders.NONE,0);
  assert.equal(typeof asyncWrapProviders.PROMISE,"number");
  const resource = new AsyncResource("portable", {triggerAsyncId: 31, requireManualDestroy: true});
  resource.runInAsyncScope(() => {
    assert.equal(executionAsyncId(), id);
    assert.equal(triggerAsyncId(), 31);
    assert.equal(executionAsyncResource(), resource);
  });
  resource.emitDestroy();
  await setImmediate();
  hook.disable();
  assert.deepEqual(steps, ["init", "before", "after", "destroy"]);
  const trace = tracingChannel("portable");
  const calls: string[] = [];
  const listeners = {
    start: () => calls.push("start"), end: () => calls.push("end"),
    asyncStart: () => calls.push("asyncStart"), asyncEnd: () => calls.push("asyncEnd"),
  };
  trace.subscribe(listeners);
  assert.equal(channel("tracing:portable:start").hasSubscribers, true);
  assert.equal(await trace.tracePromise(async () => 7), 7);
  trace.unsubscribe(listeners);
  assert.deepEqual(calls, ["start", "end", "asyncStart", "asyncEnd"]);
}

// Generated independently with the Node v24.24.0 OpenSSL provider.
async function cipherVectors() {
  const data = Buffer.from("Cavetto Node vector");
  const aad = Buffer.from("test");
  const cases = [
    ["aes-192-gcm", 24, 16, 12, "6bb2b8280f71159a8df8c60af7111fcda65db1fa32579bbfc1f16ebf4d09a1"],
    ["aes-128-gcm", 16, 11, 16, "c0d2debc0fbc4cda9b416fc305879f420762e1cf7d2881e1a03d40fcb0e910050541d5"],
    ["chacha20-poly1305", 32, 12, 16, "e535ebca474630b4f2fe80cc2a9daa892cd2f8c0461dea2923e52b029e26b27b040657"],
  ] as const;
  for (const [mode, size, nonce, tag, expected] of cases) {
    const raw = Buffer.from(Array.from({length: size}, (_, i) => i));
    const iv = Buffer.alloc(nonce, 7);
    const options = {authTagLength: tag};
    const cipher = mode === "chacha20-poly1305"
      ? createCipheriv(mode, raw, iv, options)
      : createCipheriv(mode, raw, iv, options);
    cipher.setAAD(aad);
    const bytes = Buffer.concat([cipher.update(data), cipher.final(), cipher.getAuthTag()]);
    assert.equal(bytes.toString("hex"), expected);
    const name = mode === "chacha20-poly1305" ? "ChaCha20-Poly1305" : "AES-GCM";
    const format = mode === "chacha20-poly1305" ? "raw-secret" : "raw";
    const key = await webcrypto.subtle.importKey(format, raw, name, false, ["encrypt", "decrypt"]);
    const params = {name, iv, tagLength: tag * 8, additionalData: aad};
    assert.equal(Buffer.from(await webcrypto.subtle.encrypt(params, key, data)).toString("hex"), expected);
    assert.deepEqual(Buffer.from(await webcrypto.subtle.decrypt(params, key, bytes)), data);
    bytes[bytes.length - 1] = bytes.readUInt8(bytes.length - 1) ^ 1;
    await assert.rejects(webcrypto.subtle.decrypt(params, key, bytes), {name: "OperationError"});
    const decipher = mode === "chacha20-poly1305"
      ? createDecipheriv(mode, raw, iv, options)
      : createDecipheriv(mode, raw, iv, options);
    decipher.setAAD(aad);
    decipher.setAuthTag(bytes.subarray(-tag));
    decipher.update(bytes.subarray(0, -tag));
    assert.throws(() => decipher.final());
  }
  // A carry must stop at the left edge of the 64-bit counter.
  const ctrKey = await webcrypto.subtle.importKey("raw", Buffer.alloc(16), "AES-CTR", false, ["encrypt"]);
  const ctr = {name: "AES-CTR", counter: Buffer.alloc(16, 255), length: 64};
  assert.equal(Buffer.from(await webcrypto.subtle.encrypt(ctr, ctrKey, data)).toString("hex"), "7c3afaac9ef1352ab41c23b71efb032d8c68b1");

  const spki = Buffer.from("MIGbMBAGByqGSM49AgEGBSuBBAAjA4GGAAQBRcgRodKLDLva67S2PBKJfTUcVDOzdtw1cLem114ja86aRGBUwhlDPQ5w/QHhRCfH84deBq9HWPAG21F1A+RrPNABrrxN1DctjSrknAJpfSF2bkjYUpxJzt860WKHBQ8EDThdI0O7yL1GYI1e9Q5pT+eVxboQLUNWjofzUsx5p+n4vjk=", "base64");
  const signature = Buffer.from("MIGIAkIB8T2p62lCd7xkzDyozLG4B4GlnFCyffmQJxNIKrv7K89pTiyV1QnPYjwcYEy7HLnhGQXkEqHAwW5Fr3TcFc79a8UCQgG+iqCSF5RnJSPclLdba3dZ3i3kf/9VjoMSyU0wKhSSmewk+gjaW0tyne9h81EwCYlb4hC1R8847IBFqDwfSIkBpA==", "base64");
  const ec = {name: "ECDSA", namedCurve: "P-521"};
  const publicKey = await webcrypto.subtle.importKey("spki", spki, ec, true, ["verify"]);
  const verifier = KeyObject.from(publicKey);
  assert.equal(verify("sha512", data, verifier, signature), true);
  assert.equal(verify("sha512", Buffer.alloc(1), verifier, signature), false);
  await assert.rejects(webcrypto.subtle.importKey("spki", spki, ec, true, ["sign"]), {name: "SyntaxError"});
  const xts = createCipheriv("aes-128-xts", Buffer.from(Array.from({length: 32}, (_, i) => i)), Buffer.alloc(16, 7));
  assert.equal(Buffer.concat([xts.update(data), xts.final()]).toString("hex"), "e1a46ab10e4033de54b157964028664416fa09");
  assert.equal(createHash("shake128", {outputLength: 5}).digest("hex"), "7f9c2ba4e8");
}

async function certificates() {
  assert.equal(hash("sha3-256", "abc"), "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532");
  const algorithm = {name: "HMAC", hash: "SHA-256"};
  const jwk = {kty: "oct", k: "AAECAwQFBgcICQoLDA0ODw", key_ops: ["sign", "future"]};
  const key = await webcrypto.subtle.importKey("jwk", jwk, algorithm, true, ["sign"]);
  const exported = await webcrypto.subtle.exportKey("jwk", key);
  assert.equal(exported.k, jwk.k);
  assert.deepEqual(exported.key_ops, ["sign"]);
  const repeated = {...jwk, key_ops: [...jwk.key_ops, "future"]};
  await assert.rejects(webcrypto.subtle.importKey("jwk", repeated, algorithm, true, ["sign"]), {name: "DataError"});
  const info = getCipherInfo("aes-128-cbc");
  assert.equal(info?.nid, 419);
  assert.equal(info?.blockSize, 16);
  assert.deepEqual(getCipherInfo(419), info);
  assert.equal(getCipherInfo("aes-128-cbc", {ivLength: 12}), undefined);
  assert.equal(getCipherInfo("unknown"), undefined);
  assert.throws(() => getCipherInfo(0.5), {code: "ERR_OUT_OF_RANGE"});
  const issuer = new X509Certificate(portableCerts[0]);
  const leaf = new X509Certificate(portableCerts[1]);
  assert.equal(issuer.ca, true);
  assert.equal(leaf.ca, false);
  assert.equal(leaf.subject, "CN=127.0.0.1");
  assert.equal(leaf.subjectAltName, "IP Address:127.0.0.1");
  assert.equal(leaf.issuer, issuer.subject);
  assert.equal(leaf.validFrom, "Jan  1 00:00:00 2020 GMT");
  assert.equal(leaf.serialNumber, "02");
  assert.equal(leaf.fingerprint256, "0C:71:8E:50:7C:0D:E9:D2:88:E0:51:6D:88:12:DA:12:94:1E:33:2C:10:4F:34:CF:45:91:B0:39:EB:CD:23:BD");
  assert.equal(leaf.verify(issuer.publicKey), true);
  assert.equal(leaf.verify(leaf.publicKey), false);
  assert.equal(new X509Certificate(leaf.raw).toString(), leaf.toString());
  assert.throws(() => new X509Certificate("invalid"));
  assert.equal(hash("sha256", leaf.raw), leaf.fingerprint256.replaceAll(":", "").toLowerCase());
  assert.equal(generateKeySync("aes", {length: 128}).symmetricKeySize, 16);
  await new Promise<void>((resolve, reject) => {
    generateKey("hmac", {length: 256}, (error, key) => {
      if (error) return reject(error);
      if (key.symmetricKeySize !== 32) return reject(new Error("Invalid HMAC key length"));
      resolve();
    });
  });
}

async function portableModules() {
  const combined = AbortSignal.any([AbortSignal.abort("stop")]);
  assert.equal(combined.reason, "stop");
  const timer = AbortSignal.timeout(1);
  await Promise.all([once(timer, "abort"), scheduler.wait(2)]);
  assert.equal(timer.reason.name, "TimeoutError");
  assert.equal(pathToFileURL("/a b#c").href, "file:///a%20b%23c");
  assert.equal(fileURLToPath("file:///a%20b%23c"), "/a b#c");
  assert.throws(() => fileURLToPath("file:///bad%2Fpath"));
  assert.equal(domainToUnicode(domainToASCII("bücher.de")), "bücher.de");
  assert.equal(toASCII("bücher.de"), "xn--bcher-kva.de");
  assert.equal(urlToHttpOptions(new URL("https://example.org/a?q=yes")).path, "/a?q=yes");
  assert.equal(require("node:sys"), require("node:util"));
  const output: string[] = [];
  const logger = new Console(new Writable({
    write(chunk, _encoding, done) { output.push(String(chunk)); done(); },
  }));
  logger.log("items: %d", 2);
  logger.assert(false, "missing");
  logger.assert(false, 42);
  assert.deepEqual(output, ["items: 2\n", "Assertion failed: missing\n", "Assertion failed 42\n"]);
  const warnings: unknown[][] = [];
  logger.warn = (...args: unknown[]) => { warnings.push(args); };
  logger.assert(true, "ignored");
  logger.assert(false, "items: %d", 2);
  logger.assert(false, {reason: "missing"});
  assert.deepEqual(warnings, [["Assertion failed: items: %d", 2], ["Assertion failed", {reason: "missing"}]]);
  const emitter = new EventEmitter();
  const abort = new AbortController();
  const waiter = once(emitter, "sample", {signal: abort.signal});
  abort.abort();
  await assert.rejects(waiter, {name: "AbortError"});
  assert.equal(emitter.listenerCount("sample"), 0);
  const events = on(emitter, "sample");
  emitter.emit("sample", 42);
  assert.deepEqual((await events.next()).value, [42]);
  await events.return?.();
  assert.equal(emitter.listenerCount("sample"), 0);
  const lines = createInterface({input: Readable.from(["a\r", "\nb\nc"]), crlfDelay: Infinity});
  const collected = [];
  for await (const line of lines) collected.push(line);
  assert.deepEqual(collected, ["a", "b", "c"]);
  const reader = promisedReader({input: Readable.from(["answer\n"])});
  assert.equal(await reader.question("input"), "answer");
  reader.close();

  let tested = false;
  await test("Cavetto portable", async context => {
    await context.test("nested", () => { tested = true; });
  });
  assert.equal(tested, true);
  const dots = dot((async function* () {
    yield {type: "test:pass" as const, data: {
      name: "example", testNumber: 1, testId: 1, tags: [], parentId: undefined, nesting: 0, details: {duration_ms: 1, type: "test" as const},
    }};
  })());
  assert.equal((await dots.next()).value, ".");
  await dots.return?.(undefined);
  await reporterOutputs();
}

async function reporterOutputs() {
  const {junit,lcov,spec,tap} = require("node:test/reporters") as typeof import("./test-reporters.ts");
  const error = Object.assign(new Error("broken"), {code:"EFAIL"});
  Object.defineProperty(error, "stack", {value:"", enumerable:false});
  const tapLines: string[] = [];
  for await (const line of tap([
    {type:"test:start",data:{name:"group"}},
    {type:"test:pass",data:{name:"child #1",nesting:1,testNumber:4,skip:"later"}},
    {type:"test:plan",data:{nesting:1,count:4}},
    {type:"test:stdout",data:{message:"first\r\n\nsecond\n"}},
    {type:"test:fail",data:{name:"group",testNumber:1,file:"app.ts",line:4,column:8,
      details:{duration_ms:2,type:"suite",error}}},
    {type:"test:plan",data:{count:1}},
  ])) tapLines.push(line);
  assert.deepEqual(tapLines, [
    "TAP version 13\n", "# Subtest: group\n", "    ok 4 - child \\#1 # SKIP later\n",
    "      ---\n      ...\n", "    1..4\n", "# first\n", "# second\n", "not ok 1 - group\n",
    "  ---\n  duration_ms: 2\n  type: 'suite'\n  location: 'app.ts:4:8'\n  error: 'broken'\n  code: 'EFAIL'\n  ...\n",
    "1..1\n",
  ]);
  const wrapped = Object.assign(new Error("wrapper", {
    cause: {message:"mismatch",expected:1,actual:2,operator:"strictEqual"},
  }), {code:"ERR_TEST_FAILURE",failureType:"testCodeFailure"});
  let assertion = "";
  for await (const part of tap([{type:"test:fail",data:{testNumber:1,details:{error:wrapped}}}])) assertion += part;
  assert.ok(assertion.includes("  error: 'mismatch'\n  code: 'ERR_TEST_FAILURE'\n"));
  assert.ok(assertion.includes("  expected: 1\n  actual: 2\n  operator: 'strictEqual'\n"));
  assert.ok(!assertion.includes("\n1.."));
  const suite = {name:"group",nesting:0,details:{duration_ms:123}};
  const leaf = {name:'a < "&',nesting:1,details:{duration_ms:5},skip:"later"};
  const events = [
    {type:"test:start",data:suite},
    {type:"test:start",data:leaf},
    {type:"test:pass",data:leaf},
    {type:"test:pass",data:suite},
    {type:"test:diagnostic",data:{message:"done--",nesting:0}},
  ];
  const parts:string[] = [];
  for await (const chunk of junit(events)) parts.push(chunk);
  const xml = parts.join("");
  assert.ok(xml.includes('tests="1" failures="0" skipped="1"'));
  assert.ok(xml.includes('name="a &lt; &quot;&amp;" time="0.005000"'));
  assert.ok(xml.includes('<skipped type="skipped" message="later"/>'));
  assert.ok(xml.includes('<!-- done&#45;&#45; -->'));
  const streamOutput = (stream:import("node:stream").Transform, input:unknown[]) => {
    return new Promise<string>((resolve,reject)=>{
      let output = "";
      stream.on("data",chunk=>{ output+=String(chunk); });
      stream.once("error",reject);
      stream.once("end",()=>resolve(output));
      for (const item of input) stream.write(item);
      stream.end();
    });
  };
  assert.equal(await streamOutput(spec(),events),'▶ group\n  ﹣ a < "& (5ms) # later\n✔ group (123ms)\nℹ done--\n');
  const file = {
    path:"/src/m.js",functions:[{name:"",line:4,count:2}],totalFunctionCount:1,coveredFunctionCount:1,
    branches:[{line:4,count:0}],totalBranchCount:1,coveredBranchCount:0,
    lines:[{line:5,count:0},{line:4,count:1}],totalLineCount:2,coveredLineCount:1,
  };
  const summary = {workingDirectory:"/src",files:[file,{...file,path:"/src/lib/n.js"}]};
  const record = "FN:4,anonymous_0\nFNDA:2,anonymous_0\nFNF:1\nFNH:1\nBRDA:4,0,0,0\nBRF:1\nBRH:0\nDA:4,1\nDA:5,0\nLH:1\nLF:2\nend_of_record\n";
  const coverage = await streamOutput(lcov(),[...events,{type:"test:coverage",data:{summary}}]);
  assert.equal(coverage,"TN:\nSF:m.js\n"+record+"SF:lib/n.js\n"+record);
  assert.equal(file.lines[0]?.line,5);
}

async function histogramTiming() {
  const perf = process.getBuiltinModule("perf_hooks");
  const histogram = perf.createHistogram();
  const sync = perf.timerify((value:number)=>value+1,{histogram});
  const asyncFn = perf.timerify(async ()=>{await setTimeout(3);return 11;},{histogram});
  assert.equal(sync(9),10);
  assert.equal(await asyncFn(),11);
  assert.equal(histogram.count,2);
  assert.ok(histogram.max>=1000000);
  assert.throws(()=>perf.timerify(sync,{histogram:{} as typeof histogram}),{code:"ERR_INVALID_ARG_TYPE"});
  const sample = perf.createHistogram() as typeof histogram & {
    meanCI(options?:{confidence:number}):{mean:number;lower:number;upper:number};
    percentileCI(p:number):{value:number;lower:number;upper:number};
    cdf(v:number):number; countAt(v:number):number; ksTest(h:unknown):number;
  };
  for (const n of [1,2,3,4,5]) sample.record(n);
  const ci = sample.meanCI();
  assert.equal(ci.mean,3);
  assert.ok(ci.lower<ci.mean && ci.upper>ci.mean);
  assert.equal(sample.percentileCI(50).value,3);
  assert.equal(sample.ksTest(sample),0);
  assert.equal(sample.countAt(3),1);
  assert.equal(sample.cdf(3),0.6);
  assert.ok(Number.isFinite(sample.meanCI({confidence:1-Number.EPSILON/2}).upper));
}

async function timeline() {
  const batches: string[][] = [];
  const marks = new PerformanceObserver(list => batches.push(list.getEntries().map(entry => entry.name)));
  marks.observe({entryTypes: ["mark", "mark"]});
  performance.mark("discarded");
  marks.observe({entryTypes: []});
  assert.deepEqual(marks.takeRecords(), []);
  await setImmediate();
  assert.deepEqual(batches, []);
  marks.observe({type: "mark"});
  assert.throws(() => marks.observe({entryTypes: ["measure"]}), {name: "InvalidModificationError"});
  performance.mark("drained");
  assert.deepEqual(marks.takeRecords().map(entry => entry.name), ["drained"]);
  await setImmediate();
  assert.deepEqual(batches, [[]]);
  marks.disconnect();
  performance.clearMarks("discarded");
  performance.clearMarks("drained");
  const observed = new Promise<number>((resolve, reject) => {
    const observer = new PerformanceObserver(list => {
      observer.disconnect();
      const entry = list.getEntriesByName("duration")[0];
      if (entry) resolve(entry.duration);
      else reject(new Error("Missing measure"));
    });
    observer.observe({entryTypes: ["measure"]});
  });
  const timing = process.getBuiltinModule("perf_hooks");
  assert.equal(timing.eventLoopUtilization,performance.eventLoopUtilization);
  const beforeWait = timing.eventLoopUtilization();
  await setTimeout(12);
  const afterWait = performance.eventLoopUtilization();
  const delta = performance.eventLoopUtilization(afterWait,beforeWait);
  assert.equal(delta.active,afterWait.active-beforeWait.active);
  assert.equal(delta.idle,afterWait.idle-beforeWait.idle);
  assert.ok(delta.idle > 0 && delta.active >= 0);
  assert.equal(delta.utilization,delta.active/(delta.active+delta.idle));
  assert.equal(performance.nodeTiming.idleTime,afterWait.idle);
  assert.ok(performance.nodeTiming.loopStart >= 0);
  assert.ok(performance.nodeTiming.bootstrapComplete >= 0);
  performance.mark("start", {startTime: 2});
  performance.mark("end", {startTime: 6});
  assert.equal(performance.measure("duration", "start", "end").duration, 4);
  assert.equal(await observed, 4);
  performance.clearMarks();
  performance.clearMeasures();
  assert.equal(performance.getEntriesByName("duration").length, 0);
}

function wasiImports() {
  const {WASI} = process.getBuiltinModule("wasi");
  const wasi = new WASI({version:"preview1",args:["α","b"],env:{key:"value"},returnOnExit:true});
  const memory = new WebAssembly.Memory({initial:1});
  const api = wasi.wasiImport;
  assert.equal(Reflect.get(wasi.getImportObject(),"wasi_snapshot_preview1"),api);
  assert.throws(()=>api.args_sizes_get(0,4),{code:"ERR_WASI_NOT_STARTED"});
  const instance = {exports:{memory,_start(){
    assert.equal(api.args_sizes_get(0,4),0);
    const view = new DataView(memory.buffer);
    assert.equal(view.getUint32(0,true),2);
    assert.equal(view.getUint32(4,true),5);
    assert.equal(api.args_get(8,24),0);
    assert.equal(view.getUint32(12,true),27);
    assert.equal(Buffer.from(memory.buffer,24,5).toString(),"α\0b\0");
    assert.equal(api.environ_get(32,36),0);
    assert.equal(Buffer.from(memory.buffer,36,10).toString(),"key=value\0");
    assert.equal(api.clock_time_get(0,0n,48),0);
    assert.ok(view.getBigUint64(48,true)>0n);
    assert.equal(api.args_sizes_get(65536,4),61);
    memory.grow(1);
    assert.equal(api.random_get(65536,16),0);
    assert.equal(api.args_sizes_get(65536,4),0);
    assert.equal(new DataView(memory.buffer).getUint32(65536,true),2);
    api.proc_exit(7);
    assert.fail("proc_exit returned");
  }}};
  assert.equal(wasi.start(instance),7);
  assert.throws(()=>wasi.initialize(instance),{code:"ERR_WASI_ALREADY_STARTED"});
  const reactor = new WASI({version:"unstable"});
  assert.equal(Reflect.get(reactor.getImportObject(),"wasi_unstable"),reactor.wasiImport);
  let initialized = false;
  reactor.initialize({exports:{memory,_initialize(){ initialized = true; }}});
  assert.ok(initialized);
  const custom = new WASI({version:"preview1",args:["ok"]}) as InstanceType<typeof WASI> & {
    finalizeBindings(instance:{exports:object}, options:{memory:WebAssembly.Memory}):void;
  };
  custom.finalizeBindings({exports:{}},{memory});
  assert.equal(custom.wasiImport.args_sizes_get(0,4),0);
  assert.equal(new DataView(memory.buffer).getUint32(0,true),1);
}

async function commonRuntime() {
  wasiImports();
  const binary = process.getBuiltinModule("buffer");
  assert.equal(binary.constants.MAX_LENGTH,binary.kMaxLength);
  assert.equal(binary.constants.MAX_STRING_LENGTH,binary.kStringMaxLength);
  assert.equal(Object.getOwnPropertyDescriptor(binary.constants,"MAX_LENGTH")?.writable,false);
  assert.throws(()=>" ".repeat(binary.kStringMaxLength + 1), RangeError);
  const repl = process.getBuiltinModule("repl") as typeof import("node:repl") & {
    isValidSyntax(source:string): boolean;
  };
  for (const expression of ["function(){}", "const a=42", "await a()", "throw Error('never run')"]) {
    assert.equal(repl.isValidSyntax(expression),true);
  }
  for (const invalid of ["function f(", "let a; let a;", "const a =", "return 1", "import a from 'b'"]) {
    assert.equal(repl.isValidSyntax(invalid),false);
  }
  const mod = require("node:module") as typeof import("node:module");
  const source = new mod.SourceMap({version:3, file:"a.js", sources:["file.ts"], names:["f"],
    mappings:"AAAAA,CACE",sourcesContent:["let a = 0;"],sourceRoot:""});
  const mapped = source.findEntry(0,1);
  assert.ok("originalColumn" in mapped && mapped.originalColumn === 2);
  assert.deepEqual(source.findOrigin(1,3),{fileName:"file.ts",lineNumber:2,columnNumber:4,name:"f"});
  const parent = new mod.Module("/parent.js");
  const child = new mod.Module("/child.js",parent);
  assert.equal(parent.children[0],child);
  assert.equal(child.require("path"),path);
  assert.equal(mod.wrap("abc"),"(function (exports, require, module, __filename, __dirname) { abc\n});");
  const util: typeof import("node:util") & {
    isPartialDeepStrictEqual(a: unknown,b: unknown): boolean;
    debounce(fn: (n: number)=>number, delay: number): ((n: number)=>Promise<number>) &
      {pendingCount: number; flush(): void; cancel(): void};
    throttle(fn: (n: number)=>number, count: number, delay: number, options: {concurrency: number}):
      ((n: number)=>Promise<number>) & {pendingCount: number; activeCount: number};
  } = require("node:util");
  const watched=new AbortController();
  const liveResource={};
  const done=util.aborted(watched.signal,liveResource);
  watched.abort();
  await done;
  await util.aborted(watched.signal,liveResource);
  await assert.rejects(util.aborted(watched.signal,null),{code:"ERR_INVALID_ARG_TYPE"});
  assert.deepEqual(util.diff("ab","ba"),[[1,"a"],[0,"b"],[-1,"a"]]);
  assert.deepEqual(util.diff(["file","X"],["file","Y"]),[[0,"file"],[1,"X"],[-1,"Y"]]);
  assert.deepEqual(util.diff("same","same"),[]);
  assert.throws(()=>Reflect.apply(util.diff,null,[[1],"a"]),{code:"ERR_INVALID_ARG_TYPE"});
  assert.equal(util.formatWithOptions({numericSeparator:true},"%d %i %f %j %s",
    -0,123456n,"123.5px",{x:1},{a:[1,2]}),'-0 123_456n 123.5 {"x":1} { a: [Array] }');
  assert.equal(util.formatWithOptions({colors:true},"%d %s %O",42,1n,3),"42 1n \x1b[33m3\x1b[39m");
  assert.equal(util.format("%%%s%% %o","hi"),"%hi% %o");
  const recursive:unknown[]=[];
  recursive.push(recursive);
  assert.equal(util.format("%j",recursive),"[Circular]");
  assert.throws(()=>util.format("%j",{toJSON(){throw new TypeError("custom JSON error");}}),/custom JSON error/);
  assert.equal(util.format("%i %f %d",Symbol(),-0,3n),"NaN 0 3n");
  assert.equal(util.format("%s",{toString(){return "own conversion";}}),"own conversion");
  assert.equal(util.isPartialDeepStrictEqual({x:[1,2,3],extra:true},{x:[1,3]}),true);
  assert.equal(util.isPartialDeepStrictEqual([1,2],[2,1]),false);
  assert.equal(util.isPartialDeepStrictEqual(new Map([[1,{a:1,b:2}]]),new Map([[1,{b:2}]])),true);
  assert.equal(util.isPartialDeepStrictEqual(new Set([{x:1},{x:2}]),new Set([{}, {x:1}])),false);
  assert.equal(util.isPartialDeepStrictEqual(new Set([{x:1},{x:2}]),new Set([{x:1},{}])),true);
  assert.equal(util.styleText("#fc0","X",{validateStream:false}),"\x1b[38;2;255;204;0mX\x1b[39m");
  assert.equal(util.toUSVString("😀\ud801"),"😀\ufffd");
  assert.equal(util.parseEnv('export NAME="a # b"').NAME,"a # b");
  assert.equal(util.getSystemErrorName(-2),"ENOENT");
  const errors = util.getSystemErrorMap();
  errors.delete(-2);
  assert.equal(util.getSystemErrorMap().get(-2)?.[0],"ENOENT");
  const fired: number[] = [];
  const deferred = util.debounce(n => {fired.push(n); return n;},100);
  const promises = [deferred(1),deferred(2)];
  assert.equal(deferred.pendingCount,2);
  deferred.flush();
  assert.deepEqual(await Promise.all(promises),[2,2]);
  assert.deepEqual(fired,[2]);
  const rejected = deferred(3);
  deferred.cancel();
  await assert.rejects(rejected,{code:"ABORT_ERR"});
  const limited = util.throttle(n => n+1,2,5,{concurrency:1});
  const calls = [limited(1),limited(2),limited(3)];
  assert.equal(limited.pendingCount,2);
  assert.deepEqual(await Promise.all(calls),[2,3,4]);
  assert.equal(limited.activeCount,0);
  const output: string[] = [];
  const cursor = new Readline(new Writable({
    write(chunk,_encoding,done) {output.push(String(chunk));done();}
  }));
  cursor.cursorTo(8).rollback().cursorTo(2,3).clearScreenDown();
  assert.equal(output.length,0);
  await cursor.commit();
  assert.equal(output.join(""),"\x1b[4;3H\x1b[0J");
  const rlSnaps: string[] = [];
  const rlInput = new PassThrough();
  const rl = createInterface({input:rlInput, terminal:true});
  rl.on("history", history => rlSnaps.push("history " + history[0]));
  rl.on("line", line => rlSnaps.push("line " + line));
  rl.write("ac");
  rl.write(null, {name:"left"});
  rl.write("b");
  rl.write("\n");
  assert.deepEqual(rlSnaps, ["history abc","line abc"]);
  rl.write("😀");
  rl.write(null, {name:"backspace"});
  assert.equal(rl.line, "");
  rl.close();
  assert.throws(() => createInterface({input:rlInput, tabSize:-1}), {code:"ERR_OUT_OF_RANGE"});
  const os: typeof import("node:os") = require("node:os");
  assert.equal(os.arch(),process.arch);
  assert.ok(os.availableParallelism() >= 1);
  if (typeof process.getuid === "function" && os.type() === "Linux") {
    assert.ok(os.totalmem() >= os.freemem());
    assert.ok(os.uptime() > 0);
    assert.equal(os.loadavg().length,3);
    assert.ok(os.release().length);
    assert.ok(process.memoryUsage().rss > 0 && process.memoryUsage.rss() > 0);
    const cpu = process.cpuUsage();
    const delta = process.cpuUsage(cpu);
    assert.ok(delta.user >= 0 && delta.system >= 0);
    const interfaces = Object.values(os.networkInterfaces()).flat();
    assert.ok(interfaces.some(addr => addr?.internal && addr.address === "127.0.0.1" &&
      addr.family === "IPv4" && addr.cidr === "127.0.0.1/8"));
    assert.throws(() => os.getPriority(-1), {code:"ERR_SYSTEM_ERROR"});
    if (native) assert.throws(() => os.setPriority(os.getPriority()), {code:"ERR_SYSTEM_ERROR"});
  }
  assert.equal(process.stdout.fd,1);
  assert.equal(process.stderr.fd,2);
  const rejection = new EventEmitter({captureRejections:true});
  const failure = new Promise<Error>(resolve => rejection.once("error",resolve));
  rejection.on("test",async () => {throw Error("captured");});
  rejection.emit("test");
  assert.equal((await failure).message,"captured");
}

async function main() {
  assert.equal(posix, path.posix);
  assert.equal(win32, path.win32);
  assert.equal(posix.normalize("/a/../b"), "/b");
  assert.equal(win32.join("C:\\a", "b"), "C:\\a\\b");
  assert.equal(win32.format({name: "b", ext: "txt"}), "b.txt");
  await scheduled();
  await commonRuntime();
  await histogramTiming();
  await streams();
  await instrumentation();
  assert.equal(isatty(999999), false);
  assert.throws(() => new ReadStream(-1), {code: "ERR_INVALID_FD"});
  const tracing = createTracing({categories: ["node.async_hooks", "node.perf.usertiming"]});
  assert.equal(tracing.enabled, false);
  if (native) {
    let timing = 0;
    let hooks = 0;
    const times = channel("node.perf.usertiming");
    const resources = channel("node.async_hooks");
    const onTime = () => { timing++; };
    const onHook = () => { hooks++; };
    times.subscribe(onTime);
    resources.subscribe(onHook);
    tracing.enable();
    assert.ok(getEnabledCategories()?.includes("node.async_hooks"));
    await timeline();
    tracing.disable();
    assert.equal(getEnabledCategories(), undefined);
    times.unsubscribe(onTime);
    resources.unsubscribe(onHook);
    assert.equal(timing, 3);
    assert.ok(hooks >= 3);
  } else {
    await timeline();
  }
  await cipherVectors();
  await certificates();
  await portableModules();
  return {status: "PASS", portable: true};
}
void main().then(report, error => {
  report({status: "FAIL", error: String(error), stack: error.stack});
  if (!native) process.exitCode = 1;
});
