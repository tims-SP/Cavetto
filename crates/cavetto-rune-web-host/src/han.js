// The release and local preview ship the same licensed face (tools/build_han.py).
// Register only with Rune. The package reviewer owns its separate DOM font.
export async function requestHan(staticWeb, done) {
  await Promise.resolve();
  let bytes = new Uint8Array(0);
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
    if (response.ok) bytes = new Uint8Array(await response.arrayBuffer());
  } catch {
    // Keep the current fallback on a network, timeout or integrity failure.
  } finally {
    clearTimeout(timer);
    done(bytes);
  }
}
