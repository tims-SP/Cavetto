// Exercised through tools/build.mjs and the regular SpiderMonkey activation path.
import {createRequire, isBuiltin} from "node:module";
import {MessageChannel, receiveMessageOnPort, Worker} from "node:worker_threads";
import {readFile, writeFile} from "node:fs/promises";
import {createHash} from "node:crypto";
import {join} from "path";
import {setTimeout as delay} from "node:timers/promises";

declare function cavettoEmit(batch: string): void;
const load = createRequire("/app/entry.js");
function check(ok: boolean, message: string) {
  if (!ok) throw new Error(message);
}

cavettoEmit(JSON.stringify([
  ["create", 1, "fragment", "", ""], ["create", 2, "text", "", "pending"], ["insert", 1, 2, null],
]));
const order: string[] = [];
void Promise.resolve().then(() => {
  order.push("promise");
  process.nextTick(() => order.push("nested"));
});
process.nextTick(() => order.push("tick"));

async function run() {
  check(load("node:path") === require("path") && load("path").join === join, "module identity");
  check(isBuiltin("node:sqlite") && !isBuiltin("sqlite") && !isBuiltin("vm"), "builtin allowlist");
  check(!("__cavettoNodeControl" in globalThis), "host control leaked");
  for (const launch of [
    () => new Worker("./unbundled.ts"),
    () => new Worker("throw new Error()", {eval: true}),
  ]) {
    let denied = false;
    try { launch(); } catch { denied = true; }
    check(denied, "untrusted worker entry accepted");
  }
  const cancelled = new Worker("./tests/node/calculator.ts");
  check(await cancelled.terminate() === 1 && cancelled.threadId === -1, "worker termination");
  const shared = new Int32Array(new SharedArrayBuffer(4));
  const copy = new Uint8Array([7]);
  const worker = new Worker("./tests/node/calculator.ts", {
    workerData: {factor: 7, nested: {shared, copy}, alias: shared},
  });
  copy[0] = 0;
  const answer = new Promise<number>((resolve, reject) => {
    worker.once("message", resolve);
    worker.once("error", reject);
  });
  worker.postMessage(6);
  check(await answer === 42, "isolated worker");
  check(Atomics.load(shared, 0) === 42, "worker shared view");
  const {port1, port2} = new MessageChannel();
  const data = {value: "before"};
  port1.postMessage(data);
  data.value = "after";
  check(receiveMessageOnPort(port2)?.message.value === "before", "message clone");
  const message = new Promise<string>(resolve => port2.once("message", resolve));
  port1.postMessage("hello");
  const text = await message;
  port1.close();
  const file = join("sample", "..", "result.txt");
  await writeFile(file, text);
  await delay(1);
  const bytes = await readFile(file);
  check(order.join(",") === "tick,promise,nested", "checkpoint: " + order);
  return createHash("sha256").update(bytes).digest("hex");
}
void run().then(
  result => cavettoEmit(JSON.stringify([["text", 2, result]])),
  error => cavettoEmit(JSON.stringify([["text", 2, "failed: " + String(error)]])),
);
