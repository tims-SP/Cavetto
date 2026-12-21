// @ts-check
'use strict';

// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
// Like video_decoder.cjs this is a standalone Node check. The media build
// can exercise the actual Web reactor without building the TS applications.
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { loadWasm } = require('./video_decoder.cjs');

const WIDTH = 320;
const HEIGHT = 180;
const FRAME_US = 500_000;
const FRAMES = 8;
// null means uninterrupted playback. The last pass rewinds this same handle.
const TARGETS = [null, 150_000, 1_765_000, 3_500_000, 3_500_001, 3_750_000, 3_999_999, 0];

/** @param {Uint8Array} bytes */
function digest(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

/**
 * The clips are silent, two frames per second, and remuxed without
 * re-encoding. All seeks must return the exact remaining frame sequence.
 * @param {WebAssembly.Module} module
 * @param {string} directory
 * @param {string} file
 * @param {number} width
 * @param {number} height
 */
async function examine(module, directory, file, width, height) {
  const { instantiateWasi } = await import('../../platforms/web/cavetto-wasi.js');
  const bytes = readFileSync(join(directory, file));
  const { decoder, handle, bytesRead } = await loadWasm(module, bytes, instantiateWasi);
  assert(handle, file + ' failed to open');
  /** @type {Buffer[]} */
  const pictures = [];
  const passes = [];
  try {
    assert.equal(decoder.cv_has_audio(handle), 0);
    assert.equal(decoder.cv_duration_us(handle), BigInt(FRAMES * FRAME_US));
    for (const target of TARGETS) {
      const start = target ?? 0;
      const label = file + (target === null ? ' linear' : ' seek ' + target);
      const first = Math.floor(start / FRAME_US);
      let index = first;
      let firstUs = null;
      let firstRgba = null;
      if (target !== null) assert.equal(decoder.cv_seek(handle, BigInt(target)), 0, label);
      for (let step = 0; ; step++) {
        assert(step < 512, label + ' did not reach EOF');
        const kind = decoder.cv_next(handle);
        if (kind === 0) break;
        if (kind === 3) continue;
        assert.equal(kind, 1, label + ' expected a picture');
        assert(index < FRAMES, label + ' extra picture');
        const pts = decoder.cv_pts_us(handle);
        assert.equal(pts, BigInt(Math.max(start, index * FRAME_US)), label);
        assert.equal(decoder.cv_width(handle), width, label + ' width');
        assert.equal(decoder.cv_height(handle), height, label + ' height');
        const length = decoder.cv_len(handle) >>> 0;
        const ptr = decoder.cv_data(handle) >>> 0;
        assert.equal(length, width * height * 4, label);
        assert(ptr, label + ' missing pixels');
        const rgba = new Uint8Array(decoder.memory.buffer, ptr, length);
        if (index === first) {
          firstUs = Number(pts);
          firstRgba = digest(rgba);
        }
        // Never retain a view of linear memory across a decoder call.
        if (target === null) pictures.push(Buffer.from(rgba));
        else assert(pictures[index]?.equals(rgba), label + ' mismatched frame ' + index);
        index++;
      }
      assert.equal(index, FRAMES, label + ' missing picture');
      assert(firstUs !== null && firstRgba);
      passes.push({ targetUs: target, firstUs, frames: index - first, firstRgba });
    }
    assert.equal(new Set(pictures.map(digest)).size, FRAMES, file + ' duplicate frames');
    return { pictures, report: { file, sha256: digest(bytes), width, height, bytesRead: bytesRead(), passes } };
  } finally {
    decoder.cv_close(handle);
  }
}

/**
 * A +90° display matrix rotates counterclockwise. A 2:1 sample aspect
 * ratio doubles the horizontal span. Pair the two interpolated RGB pixels
 * back to one original sample, allowing for bilinear/chroma interpolation.
 * @param {Buffer} source
 * @param {Buffer} rotated
 * @param {Buffer} wide
 */
function compare(source, rotated, wide) {
  let error = 0;
  for (let y = 0; y < HEIGHT; y++) {
    for (let x = 0; x < WIDTH; x++) {
      const offset = (y * WIDTH + x) * 4;
      const turn = ((WIDTH - 1 - x) * HEIGHT + y) * 4;
      assert.equal(rotated.readUInt32LE(turn), source.readUInt32LE(offset), 'incorrect quarter turn');
      const left = offset * 2;
      assert.equal(source.readUInt8(offset + 3), 255);
      assert.equal(wide.readUInt8(left + 3), 255);
      assert.equal(wide.readUInt8(left + 7), 255);
      for (let channel = 0; channel < 3; channel++) {
        const mean = (wide.readUInt8(left + channel) + wide.readUInt8(left + channel + 4)) / 2;
        error += Math.abs(source.readUInt8(offset + channel) - mean);
      }
    }
  }
  const meanAbsRgbError = error / (WIDTH * HEIGHT * 3);
  assert(meanAbsRgbError < 8, 'wide image does not preserve the pattern, mean RGB error ' + meanAbsRgbError);
  return meanAbsRgbError;
}

/** @param {string[]} args */
async function main([wasm, directory, ...extra]) {
  assert(wasm && directory && !extra.length, 'usage: node tools/tests/video_geometry.cjs <reactor.wasm> <fixture-dir>');
  const { verifyVideoReactor } = await import('../../platforms/web/cavetto-wasi.js');
  const bytes = readFileSync(wasm);
  const module = await WebAssembly.compile(bytes);
  verifyVideoReactor(module);
  const base = await examine(module, directory, 'low-fps.mp4', WIDTH, HEIGHT);
  const rotated = await examine(module, directory, 'rotated.mp4', HEIGHT, WIDTH);
  const wide = await examine(module, directory, 'wide.mp4', WIDTH * 2, HEIGHT);
  const wideMeanAbsRgbErrors = base.pictures.map((picture, i) => {
    const turn = rotated.pictures[i];
    const stretch = wide.pictures[i];
    assert(turn && stretch);
    return compare(picture, turn, stretch);
  });
  console.log(JSON.stringify({ ok: true, node: process.version, wasmSha256: digest(bytes),
    rotatedExactPixels: WIDTH * HEIGHT * FRAMES, wideMeanAbsRgbErrors,
    clips: [base.report, rotated.report, wide.report] }));
}

main(process.argv.slice(2)).catch(error => {
  console.error(error);
  process.exitCode = 1;
});
