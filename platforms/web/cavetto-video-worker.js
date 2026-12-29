// A media Worker owns exactly one read-only Home Blob and one WASI reactor.
// It is not an application VM. No path or network URL comes from the caller.
import { instantiateWasi, verifyVideoReactor } from "./cavetto-wasi.js";

const MAX_FILE = 512 << 20;
const MAX_FRAME_BYTES = 64 << 20;
const MAX_AUDIO_BYTES = 1 << 20;
const INPUT_CHUNK = 1 << 20;
let lifetime = new AbortController();
let decoder, source, reader;
let stream = 0, epoch = 0;

function readAt(offset, dst, count) {
  if (!lifetime || typeof offset !== "bigint" || offset < 0n || count < 0) return -1;
  if (offset >= BigInt(source.size) || !count) return 0;
  const start = Number(offset);
  const length = Math.min(count, INPUT_CHUNK, source.size - start);
  try {
    const slot = new Uint8Array(decoder.memory.buffer, dst >>> 0, length);
    const bytes = new Uint8Array(reader.readAsArrayBuffer(source.slice(start, start + length)));
    if (bytes.length !== length) return -1;
    slot.set(bytes);
    return length;
  } catch {
    return -1;
  }
}

function retire() {
  if (!lifetime) return;
  lifetime.abort();
  lifetime = null;
  if (stream) {
    try { decoder.cv_close(stream); } catch { /* discard a trapped instance */ }
  }
  stream = 0;
  source = reader = decoder = null;
  self.close();
}

function seek(target) {
  if (!Number.isSafeInteger(target) || target < 0 || target > 86400e6 ||
      decoder.cv_seek(stream, BigInt(target)) !== 0) throw Error("seek");
}

async function open(blob, target) {
  if (!(blob instanceof Blob) || !blob.size || blob.size > MAX_FILE) throw Error("source");
  source = blob;
  reader = new FileReaderSync();
  const response = await fetch("/pkg/cavetto_video.wasm", {
    mode:"same-origin", credentials:"same-origin", redirect:"error", cache:"no-cache",
    signal:lifetime.signal,
  });
  if (!lifetime) return;
  if (!response.ok) throw Error("engine");
  const module = await WebAssembly.compileStreaming(response);
  if (!lifetime) return;
  verifyVideoReactor(module);
  const instance = await instantiateWasi(module, null, null, {
    cavetto_media:{read_at:readAt},
  });
  if (!lifetime) return;
  decoder = instance.exports;
  decoder._initialize();
  stream = decoder.cv_open(BigInt(blob.size)) >>> 0;
  if (!stream) throw Error("source");
  const duration = Number(decoder.cv_duration_us(stream));
  if (!Number.isSafeInteger(duration) || duration < -1) throw Error("duration");
  if (duration > 0 && target >= duration) target = 0;
  if (target) seek(target);
  postMessage({epoch, type:"ready", duration, audio:decoder.cv_has_audio(stream) === 1});
}

// A single AAC packet may represent only ~20ms. Crossing the main thread
// after every packet can make even a small movie silently outrun its audio.
// Return a bounded batch, respecting the available video queue slots. A
// seek or shutdown must not wait behind the rest of a long input stream.
function pull(credit) {
  const packets = [], transfers = [];
  let slots = credit?.frames ?? 1, budget = credit?.bytes ?? 1;
  if (!Number.isInteger(slots) || slots < 1 || slots > 8 ||
      !Number.isInteger(budget) || budget < 1 || budget > (32 << 20)) throw Error("credit");
  let done = false;
  for (let i = 0; i < 32; i++) {
    const kind = decoder.cv_next(stream);
    if (kind === 3) continue;
    if (kind === 0) {
      done = true;
      break;
    }
    if (kind !== 1 && kind !== 2) throw Error("decode");
    const pts = Number(decoder.cv_pts_us(stream));
    const ptr = decoder.cv_data(stream) >>> 0;
    const len = decoder.cv_len(stream) >>> 0;
    if (!Number.isSafeInteger(pts) || !ptr || !len) throw Error("frame");
    const frame = {type:kind === 1 ? "video" : "audio", pts};
    if (kind === 1) {
      slots--;
      const width = decoder.cv_width(stream) >>> 0, height = decoder.cv_height(stream) >>> 0;
      if (!width || !height || width > 8192 || height > 8192 ||
          len > MAX_FRAME_BYTES || width * height * 4 !== len) throw Error("video");
      Object.assign(frame, {width, height});
      if (decoder.cv_video_end_us) {
        const end = Number(decoder.cv_video_end_us(stream));
        if (!Number.isSafeInteger(end) || end < pts) throw Error("video");
        frame.end = end;
      }
    } else if (len > MAX_AUDIO_BYTES || len % 8) {
      throw Error("audio");
    }
    // The next cv_* call may reuse the returned pointer or grow memory.
    const bytes = new Uint8Array(decoder.memory.buffer, ptr, len).slice().buffer;
    packets.push({...frame, bytes});
    transfers.push(bytes);
    budget -= len;
    if (!slots || budget <= 0 || packets.length === 16) break;
  }
  if (credit) postMessage({epoch, type:"batch", packets, done}, transfers);
  else postMessage({epoch, ...(packets[0] ?? {type:done ? "eof" : "continue"})}, transfers);
}

self.onmessage = async ({data}) => {
  try {
    if (!lifetime) return;
    if (data.type === "close") return retire();
    if (data.type === "open" && !epoch && data.epoch === 1) {
      epoch = 1;
      await open(data.blob, data.target);
    } else if (data.type === "seek" && stream && data.epoch === epoch + 1) {
      epoch = data.epoch;
      seek(data.target);
      postMessage({epoch, type:"continue"});
    } else if (data.type === "pull" && stream && data.epoch === epoch) {
      pull(data.credit);
    } else {
      throw Error("command");
    }
  } catch (error) {
    // Do not disclose decoder output or file contents in the inspector.
    if (lifetime) postMessage({epoch, type:"error", phase:stream ? "decode" :
      (error.message === "source" ? "source" : "engine")});
    retire();
  }
};
