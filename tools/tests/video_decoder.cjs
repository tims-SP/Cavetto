'use strict';

// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
// Decode the generated 4 s, 320x180 media fixtures in Node using the same
// restricted WASI imports and read-only byte source as the browser worker.
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { readFileSync, statSync } = require('node:fs');
const { basename, join } = require('node:path');

const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const MIDDLE = 1_765_000;
const BACK = 440_000;
const LAST = 3_975_000;
// Independent expectations for generated fixtures. A decoder silently
// skipping a supported audio stream must not classify that clip as silent.
const expectations = new Map([
  ['avc-video.mp4', { frames: 60, audio: false }],
  ['avc.mp4', { frames: 60, audio: true }],
  ['low-fps.mp4', { frames: 8, audio: false }],
  ['part2.mp4', { frames: 60, audio: true }],
  ['vp8.mkv', { frames: 60, audio: true }],
  ['vp9.webm', { frames: 60, audio: true }],
]);

// The optional native reference is a single concatenation of fixture PCM,
// in the clip/seek order above. Bind every range to the corresponding native
// SHA before accepting any numeric comparison. No media is written by Node.
function nativeReference(raw, report) {
  const file = statSync(raw);
  assert(file.isFile() && file.size > 0 && file.size <= (32 << 20), 'invalid native PCM size');
  const bytes = readFileSync(raw);
  assert.equal(bytes.length, file.size);
  const source = readFileSync(report);
  const records = JSON.parse(source.toString('utf8'));
  assert.deepEqual(records.map(row => row.file), [...expectations.keys()]);
  let cursor = 0;
  return {
    clip(name) {
      const row = records.find(item => item.file === name);
      assert.deepEqual(row.tests.map(t => t.offset), [-1, MIDDLE, BACK, LAST, 0]);
      return {
        row,
        pass(target, summary, pcm) {
          const sample = row.tests.find(t => t.offset === (target ?? -1));
          assert.deepEqual([
            summary.videoFrames, summary.firstVideoUs, summary.lastVideoUs, summary.firstRgba,
            summary.videoSha256, summary.stereoSamples, summary.firstAudioUs, summary.endAudioUs,
          ], [
            sample.v, sample.firstFrame, sample.lastFrame, sample.firstRgba,
            sample.videoSha, sample.a, sample.firstAudio, sample.endAudio,
          ], 'native and Wasm timestamps, frame bytes or counts differ');
          const end = cursor + pcm.length;
          assert(end <= bytes.length, 'short native PCM');
          const reference = bytes.subarray(cursor, end);
          cursor = end;
          assert.equal(digest(reference), sample.audioSha, 'native PCM digest mismatch');
          return comparePcm(reference, pcm);
        },
      };
    },
    finish() {
      assert.equal(cursor, bytes.length, 'trailing native PCM');
      return { reportSha256: digest(source), pcmSha256: digest(bytes) };
    },
  };
}

function comparePcm(reference, pcm) {
  let maxAbs = 0, squares = 0, different = 0;
  for (let i = 0; i < pcm.length; i += 4) {
    const diff = Math.abs(reference.readFloatLE(i) - pcm.readFloatLE(i));
    if (diff !== 0) different++;
    maxAbs = Math.max(maxAbs, diff);
    squares += diff * diff;
  }
  // At most one normalized 24-bit PCM step, including every quiet sample.
  // A NaN also fails this bound. Preserve both raw digests for exact replay.
  assert(maxAbs <= 2 ** -23, 'native PCM differs by more than one signed 24-bit step');
  const values = pcm.length / 4;
  return { values, different, maxAbs, rms: values ? Math.sqrt(squares / values) : 0 };
}

async function loadWasm(module, bytes, instantiateWasi) {
  let readBytes = 0;
  function read_at(offset, dst, count) {
    assert(typeof offset === 'bigint' && offset >= 0n);
    assert(count > 0 && count <= 1 << 20 && offset + BigInt(count) <= BigInt(bytes.length));
    const block = new Uint8Array(instance.exports.memory.buffer, dst >>> 0, count);
    block.set(bytes.subarray(Number(offset), Number(offset) + count));
    readBytes += count;
    return count;
  }
  const instance = await instantiateWasi(module, null, null, { cavetto_media: { read_at } });
  const decoder = instance.exports;
  decoder._initialize();
  const handle = decoder.cv_open(BigInt(bytes.length)) >>> 0;
  assert(readBytes > 0, 'decoder did not inspect the supplied bytes');
  return { decoder, handle, bytesRead: () => readBytes };
}

function decodePass(decoder, handle, target, hasAudio, native) {
  const pcm = [];
  if (target !== null) assert.equal(decoder.cv_seek(handle, BigInt(target)), 0, 'seek failed');
  const start = target ?? 0;
  const video = createHash('sha256');
  const audio = createHash('sha256');
  const frames = [];
  let firstAudioUs = null, lastAudioUs = null, endAudioUs = null, stereoSamples = 0, peak = 0;
  // Bound bad state machines, including a decoder stuck returning CV_AGAIN.
  for (let steps = 0; ; steps++) {
    assert(steps < 4096, 'decoder did not reach EOF');
    const kind = decoder.cv_next(handle);
    if (kind === 0) break;
    if (kind === 3) continue;
    assert(kind === 1 || kind === 2, 'unexpected cv_next result ' + kind);
    const pts = Number(decoder.cv_pts_us(handle));
    assert(Number.isSafeInteger(pts) && pts >= start, 'invalid or pre-seek timestamp');
    const ptr = decoder.cv_data(handle) >>> 0;
    const length = decoder.cv_len(handle) >>> 0;
    assert(ptr && length, 'empty frame');
    // The ABI lends this memory only until next/seek/close. Hash immediately.
    const block = new Uint8Array(decoder.memory.buffer, ptr, length);
    if (kind === 1) {
      assert.equal(decoder.cv_width(handle), 320);
      assert.equal(decoder.cv_height(handle), 180);
      assert.equal(length, 320 * 180 * 4);
      if (frames.length) assert(pts > frames.at(-1).pts, 'video timestamps must advance');
      const end = Number(decoder.cv_video_end_us(handle));
      assert(Number.isSafeInteger(end) && end > pts, 'fixture frame must cover its timestamp');
      frames.push({ pts, end, rgba: digest(block) });
      video.update(block);
    } else {
      assert(hasAudio, 'unexpected sound in a silent clip');
      assert(length <= 1 << 20 && length % 8 === 0, 'invalid stereo float PCM');
      if (lastAudioUs !== null) assert(pts >= lastAudioUs, 'audio timestamp regressed');
      firstAudioUs ??= pts;
      lastAudioUs = pts;
      stereoSamples += length / 8;
      endAudioUs = Math.round(pts + (length / 8) * 1e6 / 48000);
      for (const sample of new Float32Array(block.buffer, ptr, length / 4)) {
        assert(Number.isFinite(sample) && Math.abs(sample) <= 1, 'invalid PCM sample');
        peak = Math.max(peak, Math.abs(sample));
      }
      if (native) {
        assert(stereoSamples <= 5 * 48000, 'too much fixture audio');
        pcm.push(Buffer.from(block)); // The ABI loan ends at cv_next.
      }
      audio.update(block);
    }
  }
  assert(frames.length, 'missing video');
  if (hasAudio) {
    assert(peak > 0, 'missing audible PCM');
    // Preroll can be trimmed to the next 48 kHz sample boundary.
    if (start > 0) assert(firstAudioUs - start <= Math.ceil(1e6 / 48000), 'initial audio gap');
  }
  const summary = {
    videoFrames: frames.length, firstVideoUs: frames[0].pts, lastVideoUs: frames.at(-1).pts,
    firstRgba: frames[0].rgba, stereoSamples, firstAudioUs, lastAudioUs, endAudioUs, peak,
    videoSha256: video.digest('hex'), audioSha256: audio.digest('hex'),
  };
  if (native) summary.nativePcm = native.pass(target, summary, Buffer.concat(pcm));
  return { frames, summary };
}

function verifySeek(full, pass, target) {
  // Seeking inside a frame, including the final low-fps frame, must return
  // that exact image with its timestamp clamped to the requested position.
  const index = full.frames.findLastIndex(frame => frame.pts <= target);
  assert(index >= 0);
  const expected = full.frames.slice(index);
  expected[0] = { ...expected[0], pts: target };
  assert.deepEqual(pass.frames, expected, 'seek returned a different video suffix at ' + target);
}

async function clip(module, file, instantiateWasi, native) {
  const bytes = readFileSync(file);
  const { decoder, handle, bytesRead } = await loadWasm(module, bytes, instantiateWasi);
  assert(handle, 'valid media was rejected');
  try {
    const durationUs = Number(decoder.cv_duration_us(handle));
    assert(Number.isSafeInteger(durationUs) && Math.abs(durationUs - 4_000_000) <= 100_000);
    const audio = decoder.cv_has_audio(handle);
    assert(audio === 0 || audio === 1);
    const name = basename(file);
    const expected = expectations.get(name);
    if (expected) assert.equal(Boolean(audio), expected.audio, 'audio track metadata mismatch');
    if (native) {
      assert.equal(native.row.sha256, digest(bytes), 'different native input');
      assert.equal(native.row.duration, durationUs);
      assert.equal(native.row.audio, audio);
    }
    const decode = target => decodePass(decoder, handle, target, audio, native);
    const full = decode(null);
    if (expected) assert.equal(full.frames.length, expected.frames);
    assert(new Set(full.frames.map(frame => frame.rgba)).size > 1, 'unchanging video');
    if (audio) assert(Math.abs(full.summary.stereoSamples - 4 * 48000) <= 2400);
    const middle = decode(MIDDLE);
    verifySeek(full, middle, MIDDLE);
    const back = decode(BACK);
    verifySeek(full, back, BACK);
    const last = decode(LAST);
    assert.equal(last.frames.length, 1, 'expected the final frame only');
    verifySeek(full, last, LAST);
    const replay = decode(0);
    assert.deepEqual(replay, full, 'seek(0) changed video or audio');
    if (native) assert.equal(native.row.io, bytesRead(), 'different decoder read volume');
    return { file: name, sha256: digest(bytes), durationUs, hasAudio: Boolean(audio),
      bytesRead: bytesRead(), full: full.summary, middle: middle.summary, back: back.summary,
      last: last.summary, replay: replay.summary };
  } finally {
    decoder.cv_close(handle);
  }
}

async function main([wasm, ...files]) {
  const usage = 'usage: node tools/tests/video_decoder.cjs <reactor.wasm> ' +
    '(<fixtures...> | --native-pcm <native.f32> <native.json> <fixture-dir>)';
  assert(wasm && files.length, usage);
  let reference;
  if (files[0] === '--native-pcm') {
    assert.equal(files.length, 4, usage);
    reference = nativeReference(files[1], files[2]);
    files = [...expectations.keys()].map(name => join(files[3], name));
  }
  const { instantiateWasi, verifyVideoReactor } = await import('../../platforms/web/cavetto-wasi.js');
  const bytes = readFileSync(wasm);
  const module = await WebAssembly.compile(bytes);
  verifyVideoReactor(module);
  // The bytes pass the minimum length gate. Only a clean cv_open rejection
  // counts. A trap, failed read, exit or missing import fails the test.
  const bad = await loadWasm(module, Buffer.from('21022322fffefdfc00112233', 'hex'), instantiateWasi);
  if (bad.handle) bad.decoder.cv_close(bad.handle);
  assert.equal(bad.handle, 0, 'invalid header was accepted');
  const clips = [];
  for (const file of files) {
    try {
      clips.push(await clip(module, file, instantiateWasi, reference?.clip(basename(file))));
    } catch (error) {
      throw new Error(basename(file) + ' failed to decode', { cause: error });
    }
  }
  console.log(JSON.stringify({ ok: true, node: process.version, wasmSha256: digest(bytes),
    badHeaderRejected: true, seeksUs: [MIDDLE, BACK, LAST, 0], native: reference?.finish(), clips }));
}

module.exports = { loadWasm };

if (require.main === module) {
  main(process.argv.slice(2)).catch(error => {
    console.error(error);
    process.exitCode = 1;
  });
}
