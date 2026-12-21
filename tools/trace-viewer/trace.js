// @ts-check
// Spec: docs/specs/evidence-replay-and-testing.md (FTR-DEV-007).
// Classic scripts keep the viewer usable from file:// with no module loader or server.
"use strict";

class TraceError extends Error {}

/**
 * @param {unknown} condition
 * @param {string} message
 * @returns {asserts condition}
 */
function check(condition, message) {
  if (!condition) throw new TraceError(message);
}

/** @param {unknown} value @param {string} keys @returns {Record<string, unknown>} */
function fields(value, keys) {
  const names = keys.split(" ");
  check(value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === names.length && names.every(key => Object.hasOwn(value, key)),
    "Missing or unexpected trace fields.");
  return /** @type {Record<string, unknown>} */ (value);
}

/** @param {unknown} value @param {number} max @returns {unknown[]} */
function list(value, max) {
  check(Array.isArray(value) && value.length <= max, "Missing list or too many records.");
  return value;
}

/** @param {unknown} value @param {number} [min] @param {number} [max] */
function integer(value, min = 1, max = Number.MAX_SAFE_INTEGER) {
  check(typeof value === "number" && Number.isSafeInteger(value) && value >= min && value <= max,
    "Invalid trace count or size.");
  return value;
}

/** @param {unknown} value */
function printable(value) {
  check(typeof value === "string" && value.trim().length > 0 && value.length <= 256
    && !/[\p{Cc}\p{Cf}\p{Cs}]/u.test(value), "Invalid trace text.");
  return value;
}

/** @param {unknown} value @param {string[]} allowed */
function choice(value, allowed) {
  const result = printable(value);
  check(allowed.includes(result), "Unsupported trace field value.");
  return result;
}

/** @param {unknown} value */
function timestamp(value) {
  const result = printable(value);
  check(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,9})?(?:Z|[+-]\d\d:\d\d)$/.test(result)
    && Number.isFinite(Date.parse(result)) && Number(result.slice(11, 13)) < 24
    && new Date(result.slice(0, 10)).toISOString().startsWith(result.slice(0, 10)),
    "Invalid trace timestamp.");
  return result;
}

/** @param {unknown} value */
function digestText(value) {
  const result = printable(value);
  check(/^[0-9a-f]{64}$/.test(result), "Invalid SHA-256 digest.");
  return result;
}

/** @param {ArrayBuffer} bytes */
async function sha256(bytes) {
  check(crypto.subtle, "Open the viewer locally or over HTTPS for SHA-256 support.");
  const hash = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, "0")).join("");
}

/** @param {unknown} value */
function readRecording(value) {
  const record = fields(value, "recording_id app_id generation_id artifact_digest format_version created_utc finalized_utc completeness entry_count");
  check(record.format_version === 2, "Unsupported recording version.");
  return {
    id: printable(record.recording_id),
    app: printable(record.app_id),
    generation: printable(record.generation_id),
    revision: printable(record.artifact_digest),
    start: timestamp(record.created_utc),
    end: timestamp(record.finalized_utc),
    completeness: choice(record.completeness, ["complete", "partial", "incomplete"]),
    count: integer(record.entry_count, 1, 4096),
  };
}

/** @param {unknown} value @param {1 | 2} version */
function readEntry(value, version) {
  const entry = fields(value, "rec_seq family replay_policy origin_actor expected_scene_rev timestamp_utc action frame");
  const scene = entry.expected_scene_rev === null ? null : integer(entry.expected_scene_rev, 0);
  const frame = entry.frame === null ? null : fields(entry.frame,
    version === 2 ? "sha256 capture_source scene_revision" : "sha256 capture_source");
  if (frame && version === 2) {
    check(scene !== null && frame.scene_revision === scene, "Frame scene revision does not match the recorded step.");
  }
  return {
    step: integer(entry.rec_seq),
    family: choice(entry.family, ["host_input", "logical_clock", "randomness", "timer_fired",
      "async_completion", "network_gateway", "storage", "native_capability", "test_control", "state_checkpoint"]),
    policy: choice(entry.replay_policy, ["deterministic", "capture_result", "virtualized", "replay_stub", "non_replayable"]),
    actor: printable(entry.origin_actor),
    scene,
    time: timestamp(entry.timestamp_utc),
    action: entry.action === null ? null : printable(entry.action),
    frame: frame && {
      digest: digestText(frame.sha256),
      source: choice(frame.capture_source, ["window_frame", "canvas_readback", "offscreen_scene", "host_frame"]),
    },
  };
}

/** @param {unknown} value */
function readIndex(value) {
  const index = fields(value, "format version recording redacted entries assets");
  const { version } = index;
  check(index.format === "cavetto.trace" && (version === 1 || version === 2),
    "Unsupported trace format or version.");
  const expected = ["payload", "intervention_ref", "manifest", "bundle", "session_id"];
  const redacted = list(index.redacted, expected.length);
  check(redacted.length === expected.length && redacted.every((key, i) => key === expected[i]),
    "Invalid redaction manifest.");
  const recording = readRecording(index.recording);
  const entries = list(index.entries, 4096).map(entry => readEntry(entry, version));
  const first = entries[0]?.step;
  check(first && entries.every(({ step }, i) => step === first + i && step <= recording.count),
    "Empty, missing or out-of-order recording steps.");
  const links = entries.flatMap(entry => entry.frame ? [entry.frame.digest] : []);
  check(version === 1 || links.length > 0, "Missing runtime frame link.");
  check(links.length <= 128, "Too many frame references.");
  const references = new Set(links);
  let pixels = 0;
  const assets = list(index.assets, 128).map(item => {
    const asset = fields(item, "sha256 byte_size width height");
    const digest = digestText(asset.sha256);
    check(references.delete(digest), "Unreferenced or duplicate frame asset.");
    const width = integer(asset.width, 1, 16384);
    const height = integer(asset.height, 1, 16384);
    pixels += width * height;
    check(width * height <= 16777216 && pixels <= 64 * 1024 * 1024, "Frame pixel limit exceeded.");
    return { digest, width, height, size: integer(asset.byte_size, 1, 8 * 1024 * 1024) };
  });
  check(!references.size, "Missing referenced frame asset.");
  return { version, recording, entries, first, assets, redacted: expected };
}

/**
 * Restrict the decoder to static 8-bit RGB/RGBA PNG. A digest supplied by
 * the sender is not a substitute for checking the actual image dimensions.
 * @param {ArrayBuffer} bytes
 * @param {{width:number, height:number}} asset
 */
function checkPng(bytes, asset) {
  const view = new DataView(bytes);
  check(bytes.byteLength >= 45 && view.getUint32(0) === 0x89504e47 && view.getUint32(4) === 0x0d0a1a0a
    && view.getUint32(8) === 13 && view.getUint32(12) === 0x49484452
    && view.getUint32(16) === asset.width && view.getUint32(20) === asset.height
    && view.getUint8(24) === 8 && [2, 6].includes(view.getUint8(25))
    && view.getUint16(26) === 0 && view.getUint8(28) === 0, "Invalid PNG header or dimensions.");
  let hasData = false;
  let offset = 33;
  const metadata = new Map([["sRGB", 1], ["gAMA", 4], ["cHRM", 32], ["pHYs", 9]]);
  for (let chunks = 1; chunks < 4096 && offset + 12 <= bytes.byteLength; chunks++) {
    const length = view.getUint32(offset);
    const name = String.fromCharCode(...new Uint8Array(bytes, offset + 4, 4));
    offset += length + 12;
    if (name === "IEND" && length === 0 && hasData && offset === bytes.byteLength) return;
    if (name === "IDAT") {
      hasData = true;
    } else {
      check(!hasData && metadata.get(name) === length, "Unsupported PNG chunk.");
      metadata.delete(name);
    }
  }
  throw new TraceError("Damaged or oversized PNG.");
}

/** @param {File} file @param {AbortSignal} signal */
async function readTrace(file, signal) {
  const headerSize = 46;
  check(file.size <= 32 * 1024 * 1024, "File too large. The limit is 32 MiB.");
  check(file.size >= headerSize, "Missing trace header.");
  const header = await file.slice(0, headerSize).arrayBuffer();
  const utf8 = new TextDecoder("utf-8", { fatal: true });
  check(utf8.decode(header.slice(0, 10)) === "CAVTRACE1\n", "Unsupported file or trace version.");
  const size = new DataView(header).getUint32(10, true);
  let offset = headerSize + size;
  check(size > 0 && size <= 2 * 1024 * 1024 && offset <= file.size, "Missing or oversized trace index.");
  const data = await file.slice(headerSize, offset).arrayBuffer();
  const digest = Array.from(new Uint8Array(header, 14), byte => byte.toString(16).padStart(2, "0")).join("");
  check(await sha256(data) === digest, "Trace index SHA-256 mismatch.");
  signal.throwIfAborted();
  /** @type {unknown} */
  const json = JSON.parse(utf8.decode(data));
  const index = readIndex(json);
  /** @type {Map<string, Blob>} */
  const frames = new Map();
  for (const asset of index.assets) {
    signal.throwIfAborted();
    const end = offset + asset.size;
    check(end <= file.size, "Missing or truncated frame bytes.");
    const bytes = await file.slice(offset, end).arrayBuffer();
    check(await sha256(bytes) === asset.digest, "Frame SHA-256 mismatch.");
    checkPng(bytes, asset);
    signal.throwIfAborted();
    // Playback uses only verified bytes, even if the original file is replaced.
    const png = new Blob([bytes], { type: "image/png" });
    try {
      const bitmap = await createImageBitmap(png);
      bitmap.close();
    } catch {
      throw new TraceError("Invalid PNG image data.");
    }
    frames.set(asset.digest, png);
    offset = end;
  }
  check(offset === file.size, "Unexpected trailing data.");
  // Bind comments to the exact checked bytes, including range, omissions and
  // asset order. A recording ID alone can refer to many different exports.
  const verified = new Blob([header, data, ...frames.values()]);
  const traceDigest = await sha256(await verified.arrayBuffer());
  return { ...index, frames, traceDigest };
}

/**
 * @typedef {Awaited<ReturnType<typeof readTrace>>} LoadedTrace
 * @typedef {{x:number, y:number, width:number, height:number, coordinateSpace:"frame-pixel"}} FrameBounds
 * @typedef {{rec_seq:number, sha256:string, bounds:FrameBounds, text:string}} FrameAnnotation
 */

const ANNOTATION_LIMIT = 256 * 1024;

/** @param {unknown} value @param {LoadedTrace} source */
function checkedAnnotations(value, source) {
  const doc = fields(value, "format version recording_id trace_sha256 annotations");
  check(doc.format === "cavetto.trace.annotations" && doc.version === 1, "Unsupported annotation version.");
  check(doc.recording_id === source.recording.id && doc.trace_sha256 === source.traceDigest,
    "Annotations need the exact original recording file. Check the export range and frames.");
  /** @type {Map<number, FrameAnnotation>} */
  const marks = new Map();
  for (const item of list(doc.annotations, 128)) {
    const mark = fields(item, "rec_seq sha256 bounds text");
    const step = integer(mark.rec_seq);
    const frame = source.entries[step - source.first]?.frame;
    const asset = source.assets.find(entry => entry.digest === frame?.digest);
    check(asset && asset.digest === mark.sha256, "Missing or mismatched annotation frame.");
    check(!marks.has(step), "Duplicate annotation step.");
    const box = fields(mark.bounds, "x y width height coordinateSpace");
    check(box.coordinateSpace === "frame-pixel", "Unsupported annotation coordinates.");
    const x = integer(box.x, 0, asset.width - 1);
    const y = integer(box.y, 0, asset.height - 1);
    const width = integer(box.width, 1, asset.width - x);
    const height = integer(box.height, 1, asset.height - y);
    const text = mark.text;
    check(typeof text === "string" && text.length <= 256 && !/[\p{Cc}\p{Cf}\p{Cs}]/u.test(text),
      "Use a single line of up to 256 characters without control characters.");
    marks.set(step, { rec_seq: step, sha256: asset.digest, text,
      bounds: { x, y, width, height, coordinateSpace: "frame-pixel" } });
  }
  return marks;
}

/** @param {File} file @param {LoadedTrace} source */
async function readAnnotations(file, source) {
  check(file.size > 0 && file.size <= ANNOTATION_LIMIT, "Annotations must fit in 256 KiB.");
  const data = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
  return checkedAnnotations(JSON.parse(data), source);
}

/** @param {LoadedTrace} source @param {Map<number, FrameAnnotation>} marks */
function exportAnnotations(source, marks) {
  const doc = {
    format: "cavetto.trace.annotations", version: 1, recording_id: source.recording.id,
    trace_sha256: source.traceDigest, annotations: [...marks.values()].sort((a, b) => a.rec_seq - b.rec_seq),
  };
  checkedAnnotations(doc, source);
  const file = new Blob([JSON.stringify(doc)], { type: "application/json" });
  check(file.size <= ANNOTATION_LIMIT, "Annotations exceed 256 KiB.");
  return file;
}
