// The release and local preview ship the same licensed face (tools/build_han.py).
// Rune and captions share only an in-flight fetch. The reviewer owns its own face.
let pendingHan;
let fetchFailed = false;
let captionRequested = false;

async function fetchHan(staticWeb) {
  let timer;
  try {
    const controller = new AbortController();
    timer = setTimeout(() => controller.abort(), 15000);
    const path = staticWeb ? "/fonts/CavettoHan-Regular.otf" : "/assets/fonts/CavettoHan-Regular.otf";
    const integrity = "sha256-KQ8LVUVZ26zBLyuwhw3IWfOHs4ADxSQkVmiyyWNjcns=";
    const request = new Request(new URL(path, location.origin), {
      mode:"same-origin", credentials:"omit", redirect:"error", referrerPolicy:"no-referrer",
      signal:controller.signal, integrity,
    });
    if (request.integrity !== integrity) return;
    const response = await fetch(request);
    if (response.ok) return new Uint8Array(await response.arrayBuffer());
  } catch {
    // Keep the current fallback on a network, timeout or integrity failure.
  } finally {
    clearTimeout(timer);
  }
}

function loadHan(staticWeb) {
  if (fetchFailed) return;
  return pendingHan ??= fetchHan(staticWeb).then(bytes => {
    fetchFailed = !bytes?.length;
    return bytes;
  }).finally(() => { pendingHan = undefined; });
}

export async function requestHan(staticWeb, done) {
  await Promise.resolve();
  let bytes;
  try {
    bytes = await loadHan(staticWeb);
  } finally {
    done(bytes ?? new Uint8Array(0));
  }
}

export async function requestCaptionHan(staticWeb) {
  if (captionRequested) return;
  captionRequested = true;
  await Promise.resolve();
  try {
    if (typeof FontFace !== "function" || !document.fonts?.add) return;
    const bytes = await loadHan(staticWeb);
    if (!bytes?.length) return;
    const face = new FontFace("Cavetto Caption Han", bytes);
    await face.load();
    document.fonts.add(face);
  } catch {
    // Keep captions visible with the existing fallback.
  }
}
