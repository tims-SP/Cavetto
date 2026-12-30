// The packager prepends a content-addressed CACHE and an ASSETS integrity
// map. Only public release assets belong here, never a request or user file.
// A failed install cannot replace the active, complete generation.
async function discardCache(name) {
  try {
    await caches.delete(name);
  } catch {
    // Cleanup must not hide an install failure or block a complete release.
    // A later activation will retry any remaining old generations.
    console.warn("Cavetto could not remove an unused offline cache.");
  }
}

/** @param {string} path */
function catalogPath(path) {
  return path === "/v1/apps" || path.startsWith("/v1/apps/");
}

self.addEventListener("install", event => {
  event.waitUntil((async () => {
    if (!ASSETS["/index.html"] || !ASSETS["/start.js"]) throw Error("Incomplete startup manifest");
    if (Object.keys(ASSETS).some(catalogPath)) throw Error("Unexpected catalog release asset");
    const fresh = !await caches.has(CACHE);
    const cache = await caches.open(CACHE);
    try {
      await cache.addAll(Object.entries(ASSETS).map(([path, integrity]) =>
        new Request(path, {integrity, cache:"reload", credentials:"omit", redirect:"error"})));
    } catch (error) {
      // addAll is atomic. Drop only the empty cache created by this attempt.
      if (fresh) await discardCache(CACHE);
      throw error;
    }
  })());
});

self.addEventListener("activate", event => {
  event.waitUntil((async () => {
    let names;
    try {
      names = await caches.keys();
    } catch {
      // Even accessing CacheStorage may throw. The new cache is already complete.
      console.warn("Cavetto could not list previous offline caches.");
      names = [];
    }
    for (const name of names) {
      if (/^cavetto-web-v1-[a-f0-9]{64}$/.test(name) && name !== CACHE) await discardCache(name);
    }
    // Firefox can wait for a dedicated Worker blocked in Atomics.wait to
    // acknowledge the claim. Holding activation also blocks new fetches.
    void self.clients.claim().catch(() => {
      // The installed cache remains available to the next navigation.
      console.warn("Cavetto could not take control of the current page for offline use.");
    });
  })());
});

/** @param {Cache | undefined} cache @param {string} path @param {() => AbortSignal | undefined} deadline */
async function asset(cache, path, deadline) {
  const hit = await cache?.match(path).catch(() => undefined);
  if (hit) return hit;
  // A different release on the server must never fill a gap in this one.
  const signal = deadline();
  const response = await fetch(path, {
    integrity:ASSETS[path], cache:"no-store", credentials:"omit", redirect:"error",
    ...(signal ? {signal} : {}),
  });
  if (!response.ok) throw Error("Release asset unavailable");
  await cache?.put(path, response.clone()).catch(() => undefined);
  return response;
}

// Neither a script nor a style sheet is guaranteed to be available here.
function recovery() {
  return new Response(`<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>Reopen Cavetto</title><main><h1>Cavetto needs a connection</h1>
<p>Some startup files are missing. Reconnect and try again.</p>
<p>If Cavetto was updated, close all Cavetto tabs and reopen the site.
Keep your browser’s site data to preserve your workspace.</p>
<a href="/">Try again</a></main></html>`, {status:503, headers:{
    "Content-Type":"text/html; charset=utf-8", "Cache-Control":"no-store",
    "Content-Security-Policy":"default-src 'none'; base-uri 'none'; frame-ancestors 'none'",
    "Cross-Origin-Opener-Policy":"same-origin", "Cross-Origin-Embedder-Policy":"require-corp",
  }});
}

self.addEventListener("fetch", event => {
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin || url.search) return;
  const path = url.pathname === "/" ? "/index.html" : url.pathname;
  // Live subscriptions, the application catalog and its packages bypass release caches.
  if (path === "/feed.xml" || catalogPath(path) || !Object.hasOwn(ASSETS, path)) return;
  event.respondWith((async () => {
    const opening = request.mode === "navigate" && path === "/index.html";
    try {
      // Access to CacheStorage itself can be denied after installation.
      let cache;
      try {
        cache = await caches.open(CACHE);
      } catch {
        // Only the release-pinned download in asset() may fill a cache miss.
      }
      // start.js owns the normal error and retry UI. Do not hand the browser
      // an inert loading screen when that very module has been evicted.
      /** @type {AbortSignal | undefined} */
      let signal;
      function deadline() {
        if (!opening && path !== "/start.js") return;
        return signal ??= globalThis.AbortSignal?.timeout?.(60000);
      }
      if (opening) await asset(cache, "/start.js", deadline);
      return await asset(cache, path, deadline);
    } catch (error) {
      if (opening) return recovery();
      throw error;
    }
  })());
});
