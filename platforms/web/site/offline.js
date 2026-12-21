// The packager prepends a content-addressed CACHE and an ASSETS integrity
// map. Only public release assets belong here, never a request or user file.
// A failed install cannot replace the active, complete generation.
self.addEventListener("install", event => {
  event.waitUntil((async () => {
    const cache = await caches.open(CACHE);
    await cache.addAll(Object.entries(ASSETS).map(([path, integrity]) =>
      new Request(path, {integrity, cache:"reload", credentials:"omit", redirect:"error"})));
  })());
});

self.addEventListener("activate", event => {
  event.waitUntil((async () => {
    for (const name of await caches.keys()) {
      if (name.startsWith("cavetto-web-v1-") && name !== CACHE) await caches.delete(name);
    }
    await self.clients.claim();
  })());
});

self.addEventListener("fetch", event => {
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin || url.search) return;
  const path = url.pathname === "/" ? "/index.html" : url.pathname;
  if (!Object.hasOwn(ASSETS, path)) return;
  event.respondWith((async () => {
    const cache = await caches.open(CACHE);
    const hit = await cache.match(path);
    if (hit) return hit;
    // Recover evicted files only if still available in this exact version.
    const response = await fetch(path, {
      integrity:ASSETS[path], cache:"no-store", credentials:"omit", redirect:"error",
    });
    if (response.ok) await cache.put(path, response.clone()).catch(() => undefined);
    return response;
  })());
});
