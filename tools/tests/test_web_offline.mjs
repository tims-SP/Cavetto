import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import test from "node:test";
import vm from "node:vm";

const offline = await readFile(new URL("../../platforms/web/site/offline.js", import.meta.url), "utf8");
const generation = digit => `cavetto-web-v1-${digit.repeat(64)}`;

function dispatchOffline(name, caches, claim) {
  const listeners = new Map();
  vm.runInNewContext(offline, {
    self: {addEventListener(type, listener) { listeners.set(type, listener); }, clients: {claim}},
    caches, CACHE: generation("a"), ASSETS: {"/index.html": "index", "/start.js": "start"},
    Request: class extends Request {
      constructor(path, init) { super(new URL(path, "https://cavetto.invalid"), init); }
    },
    console: {warn() {}},
  });
  let pending;
  listeners.get(name)({waitUntil(promise) { pending = promise; }});
  assert.ok(pending);
  return pending;
}

test("failed installs preserve the original failure and attempt cleanup only for new caches", async () => {
  for (const exists of [true, false]) {
    const removed = [];
    const failure = new Error("asset unavailable");
    const install = dispatchOffline("install", {
      async has() { return exists; },
      async open() { return {async addAll() { throw failure; }}; },
      async delete(name) { removed.push(name); throw new Error("busy"); },
    });
    await assert.rejects(install, error => error === failure);
    assert.deepEqual(removed, exists ? [] : [generation("a")]);
  }
});

test("a busy old cache cannot strand another release or block the installed worker", async () => {
  const removed = [];
  let claims = 0;
  await dispatchOffline("activate", {
    async keys() { return [generation("b"), generation("a"), "cavetto-web-v1-keep", generation("c")]; },
    async delete(name) {
      removed.push(name);
      if (name === generation("b")) throw new Error("busy");
      return true;
    },
  }, async () => { claims++; });
  assert.deepEqual(removed, [generation("b"), generation("c")]);
  assert.equal(claims, 1);
});

test("cleanup enumeration failure still lets the installed worker claim clients", async () => {
  let claims = 0;
  await dispatchOffline("activate", {
    async keys() { throw new Error("list unavailable"); },
  }, async () => { claims++; });
  assert.equal(claims, 1);
});
