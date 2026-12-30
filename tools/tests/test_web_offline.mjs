import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import test from "node:test";
import vm from "node:vm";

const offline = await readFile(new URL("../../platforms/web/site/offline.js", import.meta.url), "utf8");
const generation = digit => `cavetto-web-v1-${digit.repeat(64)}`;

function worker(caches, claim, fetch, extras = {}) {
  const listeners = new Map();
  vm.runInNewContext(offline, {
    self: {addEventListener(type, listener) { listeners.set(type, listener); }, clients: {claim},
      location: {origin:"https://cavetto.invalid"}},
    URL, Response, fetch,
    caches, CACHE: generation("a"), ASSETS: {"/index.html": "index", "/start.js": "start", ...extras},
    Request: class extends Request {
      constructor(path, init) { super(new URL(path, "https://cavetto.invalid"), init); }
    },
    console: {warn() {}},
  });
  return listeners;
}

function dispatchOffline(name, caches, claim) {
  const listeners = worker(caches, claim);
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
  for (const caches of [undefined,
    {keys() { throw new Error("access denied"); }},
    {async keys() { throw new Error("list unavailable"); }},
  ]) {
    let claims = 0;
    await dispatchOffline("activate", caches, async () => { claims++; });
    assert.equal(claims, 1);
  }
});

function requestAsset(listeners, path = "/", mode = "navigate") {
  let pending;
  listeners.get("fetch")({
    request: {url:new URL(path, "https://cavetto.invalid").href, method:"GET", mode},
    respondWith(promise) { pending = promise; },
  });
  return pending;
}

test("catalog requests bypass even a stale manifest entry", () => {
  const paths = ["/v1/apps", "/v1/apps/org.example.one/2"];
  const listeners = worker(undefined, undefined, undefined, Object.fromEntries(paths.map(path => [path, "stale"])));
  for (const path of paths) assert.equal(requestAsset(listeners, path, "same-origin"), undefined);
});

for (const error of ["access", "open", "match"]) {
  test(`when cache ${error} fails only integrity-pinned release assets can recover`, async () => {
    const downloads = [];
    const caches = error === "access" ? undefined : {
      async open() {
        if (error === "open") throw new Error("disabled");
        return {
          async match(path) {
            if (path === "/index.html") return new Response("cached index");
            throw new Error("read unavailable");
          },
          async put() { throw new Error("read only"); },
        };
      },
    };
    const listeners = worker(caches, undefined, async (path, options) => {
      downloads.push([path, {...options}]);
      return new Response(path);
    });
    assert.equal(requestAsset(listeners, "/private"), undefined);
    assert.equal(requestAsset(listeners, "/start.js?v=1"), undefined);
    assert.equal(requestAsset(listeners, "https://other.invalid/start.js"), undefined);
    const page = await requestAsset(listeners);
    assert.equal(page.status, 200);
    assert.equal(await page.text(), error === "match" ? "cached index" : "/index.html");
    const expected = [["/start.js", "start"]];
    if (error !== "match") expected.push(["/index.html", "index"]);
    assert.deepEqual(downloads, expected.map(([path, integrity]) =>
      [path, {integrity, cache:"no-store", credentials:"omit", redirect:"error"}]));

    const mismatch = new TypeError("different release");
    const newer = worker(caches, undefined, async () => { throw mismatch; });
    const failed = await requestAsset(newer);
    assert.equal(failed.status, 503);
    assert.equal(failed.headers.get("Cache-Control"), "no-store");
    await assert.rejects(requestAsset(newer, "/start.js", "no-cors"), err => err === mismatch);
  });
}
