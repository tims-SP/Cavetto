// A private reactor per playing movie. Decode traffic is never posted to the
// application Worker or Scene. The AudioContext clock is in seconds; reactor
// timestamps and the shared captions interface are in integer microseconds.
const RATE = 48000;
const US = 1000000;
const QUEUE_LIMIT = 32 << 20;
const SOUND_LIMIT = 2 << 20;
const PREROLL_BYTES = RATE * 2 * Float32Array.BYTES_PER_ELEMENT / 8;
const failure = "Cannot decode this video. Check the file and supported codecs.";
const engineError = "Could not start the built-in video decoder. Repair the Web package.";

function disconnect(node) {
  try { node?.disconnect(); } catch { /* The output may already be gone. */ }
}

export function staticAvailable() {
  return typeof Worker === "function" && typeof WebAssembly.compileStreaming === "function";
}

export function staticDecoder(canvas, sink) {
  const ctx = canvas.getContext("2d");
  if (!ctx) throw Error(engineError);
  const worker = new Worker(new URL("./cavetto-video-worker.js", import.meta.url), {type:"module"});
  let audio, meter, levels, cancelResume;
  function releaseAudio() {
    disconnect(meter);
    void audio?.close().catch(() => { /* already closed */ });
    audio = meter = levels = null;
  }
  try {
    audio = new AudioContext({sampleRate:RATE, latencyHint:"interactive"});
    meter = audio.createAnalyser();
    meter.fftSize = 256;
    levels = new Float32Array(meter.fftSize);
    meter.connect(audio.destination);
  } catch {
    // Keep playing video even when the device has no sound.
    releaseAudio();
  }

  const frames = [], sound = [], scheduled = new Set();
  let epoch = 0, received = false, done = false, reading = false, closed = false;
  let paused = false, pendingFrame = false, anchor, cursor = 0, duration = -1, raf, bufferingAt;
  let bytes = 0, nextBytes = 0, soundBytes = 0, soundUntil = 0, hasAudio = false, frameEnd;
  let decoded = 0, presented = 0, dropped = 0, samples = 0, peak = 0;
  const clock = () => audio?.currentTime ?? performance.now() / 1000;
  const mediaTime = () => !anchor || paused ? cursor :
    Math.max(cursor, Math.round(anchor.pts + (clock() - anchor.at) * US));

  function confirmedTime() {
    // The audio clock can outlive the picture. A resume must still land
    // inside a decoded frame. Older reactors only give us the next PTS.
    const end = frameEnd ?? frames[0]?.pts ?? (done && !hasAudio ? duration : cursor);
    return Math.max(cursor, Math.min(mediaTime(), end - 1, duration > 0 ? duration - 1 : Infinity));
  }

  // Drawing a picture frees credit. Until then another pull would return
  // the same deferred packet size, and audio behind it cannot prebuffer.
  const hasCredit = () => frames.length < 8 && bytes < QUEUE_LIMIT && nextBytes <= QUEUE_LIMIT - bytes;
  function pull() {
    // Once the first picture and its preroll are ready, more pulls can
    // evict the opening samples before the first animation tick.
    if (reading || closed || done || !received || (paused && (!pendingFrame || frames.length)) ||
        !hasCredit() || (!anchor && frames.length && soundBytes >= PREROLL_BYTES) ||
        (audio && anchor && (sound.length || soundUntil - audio.currentTime > 1))) return;
    reading = true;
    const credit = {frames:paused ? 1 : 8 - frames.length, bytes:QUEUE_LIMIT - bytes};
    worker.postMessage({type:"pull", epoch, credit});
  }
  function silence() {
    for (const item of scheduled) {
      item.onended = null;
      try { item.stop(); } catch { /* Still disconnect every source. */ }
      disconnect(item);
    }
    scheduled.clear();
    sound.length = soundBytes = soundUntil = 0;
  }
  function checkOutput() {
    if (!audio || audio.state === "running") return;
    // A paused seek only paints a still. The next Play can resume the
    // suspended output with a fresh user gesture.
    if (paused && (audio.state === "suspended" || audio.state === "interrupted")) return;
    // Rebase before the next packet or tick can use a lost output.
    const pts = mediaTime();
    silence();
    releaseAudio();
    if (anchor) anchor = {pts, at:clock()};
  }
  function reset() {
    cancelAnimationFrame(raf);
    silence();
    anchor = null;
    bufferingAt = null;
    frames.length = bytes = nextBytes = 0;
    frameEnd = undefined;
    done = reading = false;
    pendingFrame = true;
  }
  function schedule(packet) {
    // One transferable packet contains interleaved f32 L,R pairs. Schedule
    // against the shared origin, trimming already elapsed samples on a stall.
    const at = anchor.at + (packet.pts - anchor.pts) / US;
    // Sparse pictures can expose a later track before its first sample
    // fits the scheduling window. Keep its PCM in the bounded input queue.
    if (at - audio.currentTime > 5) return false;
    const pcm = new Float32Array(packet.bytes);
    const elapsed = Math.max(0, audio.currentTime - at);
    const count = pcm.length / 2;
    if (elapsed >= count / RATE) return true;
    // Short Opus packets can fill every source in less than one second.
    if (scheduled.size >= 256) return false;
    const buffer = audio.createBuffer(2, count, RATE);
    const left = buffer.getChannelData(0), right = buffer.getChannelData(1);
    for (let i = 0; i < count; i++) {
      const l = pcm[i * 2], r = pcm[i * 2 + 1];
      if (!Number.isFinite(l) || !Number.isFinite(r)) throw Error(failure);
      left[i] = Math.max(-1, Math.min(1, l));
      right[i] = Math.max(-1, Math.min(1, r));
    }
    const item = audio.createBufferSource();
    item.buffer = buffer;
    scheduled.add(item);
    item.connect(meter);
    item.onended = () => {
      scheduled.delete(item);
      disconnect(item);
    };
    item.start(Math.max(at, audio.currentTime), elapsed);
    soundUntil = Math.max(soundUntil, at + buffer.duration);
    samples += count;
    return true;
  }
  function draw(frame) {
    const {width, height, pts} = frame;
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    ctx.putImageData(new ImageData(new Uint8ClampedArray(frame.bytes), width, height), 0, 0);
    cursor = pts;
    frameEnd = frame.end;
    pendingFrame = false;
    presented++;
    sink.frame(pts);
  }
  function tick() {
    if (closed || (paused && !pendingFrame)) return;
    try {
      checkOutput();
      if (!anchor && frames.length) {
        // Keep the clocks together on a busy page. Wait for up to 125ms
        // of stereo PCM before starting, but do not block a paused seek,
        // a late audio track or a full queue of large pictures.
        bufferingAt ??= performance.now();
        if (!paused && audio && hasAudio && !done && hasCredit() &&
            soundBytes < PREROLL_BYTES && performance.now() - bufferingAt < 250) {
          pull();
          raf = requestAnimationFrame(tick);
          return;
        }
        anchor = {pts:frames[0].pts, at:clock() + (audio ? .05 : 0)};
      }
      if (anchor) {
        while (sound.length && schedule(sound[0])) soundBytes -= sound.shift().bytes.byteLength;
        const now = mediaTime();
        let next;
        while (frames.length && ((!next && pendingFrame) || frames[0].pts <= now)) {
          if (next) dropped++;
          next = frames.shift();
          bytes -= next.bytes.byteLength;
        }
        if (next) draw(next);
        if (paused) return;
        if (audio && hasAudio) {
          meter.getFloatTimeDomainData(levels);
          for (const level of levels) peak = Math.max(peak, Math.abs(level));
        }
        // Keep the old one-second tail bound only when an audio track
        // could outlast the picture and its end is unavailable.
        const videoEnd = frameEnd > cursor ? frameEnd : cursor + US;
        const end = duration <= 0 ? frameEnd ?? cursor :
          hasAudio ? Math.min(duration, videoEnd) : duration;
        const pendingAudio = audio && (sound.length || audio.currentTime < soundUntil);
        if (!next && (frames.length || pendingAudio || now < frameEnd || (done && !hasAudio && now < end))) {
          sink.progress(now);
        }
        if (done && !frames.length && !sound.length && !scheduled.size && now >= end) {
          sink.ended();
          return;
        }
      } else if (done && !frames.length) {
        // An audio-only tail cannot confirm a seek even when an earlier
        // epoch drew pictures. Report failure and retain the last good PTS.
        sink.failed("No playable video frame at this position.");
        return;
      }
      pull();
      raf = requestAnimationFrame(tick);
    } catch {
      sink.failed(failure);
    }
  }
  function enqueue(packet) {
    if (packet.type === "video") {
      decoded++;
      frames.push(packet);
      bytes += packet.bytes.byteLength;
    } else if (packet.type === "audio") {
      // An out-of-range timestamp must not delay later pictures or EOF.
      if (duration > 0 && packet.pts >= duration) return;
      if (audio && !paused) {
        if (anchor && !sound.length && schedule(packet)) return;
        // A long audio-only prefix cannot grow the input queue forever.
        while (sound.length >= 128 || soundBytes + packet.bytes.byteLength > SOUND_LIMIT) {
          soundBytes -= sound.shift().bytes.byteLength;
        }
        soundBytes += packet.bytes.byteLength;
        sound.push(packet);
      }
    } else throw Error(failure);
  }
  function receive({data}) {
    // A failed pull retires this Worker, even if a seek is already queued.
    // Discard stale packets and never refill the queue behind a held frame.
    if (closed || (data.type !== "error" && (data.epoch !== epoch || (paused && !pendingFrame)))) return;
    reading = false;
    try {
      checkOutput();
      if (data.type === "ready") {
        received = true;
        duration = data.duration;
        // Opening an item with obsolete saved progress starts at zero.
        if (duration > 0 && cursor >= duration) cursor = 0;
        hasAudio = data.audio;
        // A silent movie needs neither the device clock nor a future resume().
        if (!hasAudio) releaseAudio();
      } else if (data.type === "batch") {
        for (const packet of data.packets) enqueue(packet);
        nextBytes = data.nextBytes ?? 0;
        done = data.done;
      } else if (data.type === "video" || data.type === "audio") {
        enqueue(data);
      } else if (data.type === "eof") {
        done = true;
      } else if (data.type !== "continue") {
        sink.failed(data.phase === "engine" ? engineError : failure);
        return;
      }
      pull();
    } catch {
      sink.failed(failure);
    }
  }
  worker.onmessage = receive;
  worker.onerror = event => {
    event.preventDefault();
    if (!closed) sink.failed(engineError);
  };
  worker.onmessageerror = () => { if (!closed) sink.failed(failure); };

  function request(offset, blob) {
    reset();
    cursor = Math.max(0, Math.round(offset * US));
    // An explicit forward seek past EOF still needs a decoded picture.
    if (duration > 0) cursor = Math.min(cursor, duration - 1);
    epoch++;
    reading = true;
    worker.postMessage({type:blob ? "open" : "seek", target:cursor, epoch, blob});
    raf = requestAnimationFrame(tick);
  }
  return {
    async play(blob, offset) {
      if (audio && audio.state !== "running") {
        let timer;
        try {
          await Promise.race([audio.resume(), new Promise((resolve, reject) => {
            cancelResume = resolve;
            timer = setTimeout(reject, 3000, Error("Audio timeout"));
          })]);
        } catch {
          releaseAudio();
        } finally {
          clearTimeout(timer);
          cancelResume = null;
        }
      }
      if (closed) return;
      paused = false;
      request(offset, blob);
    },
    pause() {
      const time = confirmedTime();
      paused = true;
      reset();
      pendingFrame = false;
      cursor = time;
      sink.paused(cursor);
    },
    seek(offset) { request(offset); },
    position() { return confirmedTime() / US; },
    get audioMissing() { return hasAudio && !audio; },
    stats() { return {decoded, presented, dropped, samples, peak, hasAudio, audioMissing:this.audioMissing}; },
    close() {
      if (closed) return;
      closed = true;
      cancelResume?.();
      worker.onmessage = null;
      try {
        worker.postMessage({type:"close"});
        // A stalled decode may never read the message.
        setTimeout(() => worker.terminate(), 250);
      } catch { worker.terminate(); }
      try { reset(); } finally { releaseAudio(); }
    },
  };
}
