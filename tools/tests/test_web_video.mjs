// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
// Drive the real controller and decoders with explicitly ordered platform
// callbacks. run-web-video-checkpoint.py checks decoded pixels in Chromium.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import { createBrowserPlayer } from "../../platforms/web/cavetto-video.js";

const us = 1_000_000;

function setup(t, engine, audio) {
  const reports = [];
  const paints = [];
  const commands = [];
  const bounds = {x:0, y:0, width:160, height:90, coordinateSpace:"window-logical"};
  const slot = {bounds, clip:bounds, surface:7, surfaceId:"video-output", node:7 * 2**32 + 1};
  const frame = {snapshot:{generation:1, mediaSlots:[slot]}, canvas:{left:0, top:0}};
  let video, worker, caption, raf, now = 0;
  t.mock.method(performance, "now", () => now * 1000);
  function createElement(tag) {
    const element = {
      style:{}, dataset:{}, setAttribute() {}, remove() {}, appendChild() {},
      append(canvas, text) { canvas.parentElement = this; caption = text; },
      getContext:() => ({
        drawImage(source) { paints.push(source.currentTime); },
        putImageData(image) { paints.push(image.data[0]); },
      }),
    };
    if (tag !== "video") return element;
    let serial = 0;
    const listeners = new Map();
    video = Object.assign(element, {
      videoWidth:1, videoHeight:1, readyState:2, duration:20, currentTime:0,
      addEventListener(name, fn) { listeners.set(name, fn); },
      fire(name) { listeners.get(name)({isTrusted:true}); },
      time(time) {
        this.currentTime = time;
        listeners.get("timeupdate")?.({isTrusted:true});
      },
      requestVideoFrameCallback(fn) {
        const presentedFrames = ++serial;
        this.deliver = mediaTime => fn(0, {presentedFrames, mediaTime});
        return presentedFrames;
      },
      cancelVideoFrameCallback(id) { if (id === serial) this.deliver = undefined; },
      play() { this.mutedAtPlay = !!this.muted; this.paused = false; },
      pause() { this.paused = true; },
      removeAttribute() {}, load() {},
    });
    return video;
  }
  const platform = {
    window:new EventTarget(),
    document:Object.assign(new EventTarget(), {createElement, body:{appendChild() {}}}),
    Worker:class {
      constructor() { worker = this; }
      postMessage(message) { commands.push(message); }
      terminate() {}
    },
    ImageData:class { constructor(data) { this.data = data; } },
    AudioContext:class {
      constructor() {
        if (!audio) throw new Error("no device");
        return audio;
      }
    },
    requestAnimationFrame(callback) { raf = callback; return 1; },
    cancelAnimationFrame() { raf = undefined; },
  };
  Object.assign(globalThis, platform);
  const media = {
    supported:true, frame:() => frame, report:report => reports.push(report),
    captions:class { text_at(pts) { return String(pts); } free() {} },
  };
  const player = createBrowserPlayer({
    engine, owner:7, media, wake() {}, open:async () => new Blob(["fixture"]),
  });
  t.after(() => {
    player.close();
    for (const key of Object.keys(platform)) delete globalThis[key];
  });
  return {
    player, media, paints, reports, commands,
    get video() { return video; },
    get worker() { return worker; },
    get animation() { return raf; },
    get caption() { return caption.textContent; },
    async play(id = "a", offset = 0) {
      player.start({id, path:id + ".webm"}, offset, "track", () => true);
      await Promise.resolve();
    },
    elapse(time) { now = time; },
    tick(time) { now = time; raf(); },
    post(message) { worker.onmessage({data:{epoch:1, ...message}}); },
  };
}

function videoActions(player, store) {
  const source = readFileSync(new URL("../../platforms/web/cavetto-foundation.js", import.meta.url), "utf8");
  function section(name, next) {
    const start = source.indexOf("  async function " + name + "(");
    const end = source.indexOf("  async function " + next + "(", start);
    assert.ok(start >= 0 && end > start, name);
    return source.slice(start, end);
  }
  return vm.runInNewContext(section("persistMedia", "updateMedia") +
    section("consumePlayback", "checkpointVideo") + section("applyVideos", "dispatch") +
    "\n({applyVideos, consumePlayback})", {
    player, indexes:{images:"images.json", video:"videos.json"}, MEDIA_LIMITS:{}, library:{store},
  });
}

test("an inactive seek sets a target without publishing a competing clock", async t => {
  const h = setup(t, "browser");
  const writes = [];
  const {applyVideos:apply} = videoActions(h.player, (key, state) => {
    writes.push([key, state.positions.a]);
    if (writes.length > 1) throw Error("out of space");
  });
  const before = {playlist:[{id:"a"}], current:"a", positions:{a:16.15}, subtitles:{}};
  const position = 16.15 - 10;
  const next = await apply(before, {action:"video_seek", position});
  assert.equal(next.status, "Seek target set");
  assert.equal(next.positions.a, position);
  assert.equal(before.positions.a, 16.15);
  const rejected = await apply(next, {action:"video_seek", position:1});
  assert.match(rejected.status, /Could not save/);
  assert.equal(rejected.positions.a, position);
  await h.play();
  h.video.deliver(0);
  assert.equal(await apply(next, {action:"video_seek", position:4}), next);
  assert.equal(h.player.state.seeking, true);
  assert.deepEqual(writes, [["videos.json", position], ["videos.json", 1]]);
});

for (const delivery of ["before", "after"]) {
  test("a pre-seek frame delivered " + delivery + " seeked cannot confirm the target", async t => {
    const h = setup(t, "browser");
    const {player} = h;
    await h.play();
    const video = h.video;
    video.deliver(0);
    const late = video.deliver;
    player.take();
    player.seek(6);
    assert.equal(video.muted, true);
    video.seeking = true;
    assert.throws(() => player.pause(), /seek/);
    assert.throws(() => player.seek(2), /Wait/);
    video.seeking = false;
    if (delivery === "before") {
      late(.1);
      assert.equal(player.state.seeking, true);
    }
    video.fire("seeked");
    if (delivery === "after") late(.1);
    assert.equal(player.state.seeking, true);
    assert.deepEqual(h.paints, [0]);
    h.tick(.01);
    assert.equal(player.take(), null, "seeked can still expose the old pixels");
    assert.equal(video.muted, true, "do not play the new audio over the old picture");
    if (delivery === "after") video.deliver(6);
    h.tick(.03);
    assert.deepEqual(player.take(), {id:"a", status:"Playing", position:6, save:true});
    assert.equal(h.caption, String(6 * us));
    assert.deepEqual(h.paints, [0, 6]);
    assert.equal(video.muted, false);
    player.pause();
    video.fire("pause");
    player.seek(3);
    video.fire("seeked");
    h.tick(.04);
    assert.equal(player.state.seeking, true);
    assert.deepEqual(h.paints, [0, 6]);
    h.tick(.06);
    assert.deepEqual(h.paints, [0, 6, 3]);
    assert.deepEqual(player.take(), {id:"a", status:"Paused", position:3, save:true});
    assert.equal(h.caption, String(3 * us));
  });
}

test("a seek does not unmute an already muted browser video", async t => {
  const h = setup(t, "browser");
  await h.play();
  h.video.deliver(0);
  h.video.muted = true;
  h.player.seek(6);
  h.video.fire("seeked");
  h.video.deliver(6);
  assert.equal(h.player.take().position, 6);
  assert.equal(h.video.muted, true);
});

test("a cold restore leaves a pre-muted video muted after its first frame", async t => {
  const h = setup(t, "browser");
  const opening = h.play("a", 4);
  h.video.muted = true;
  await opening;
  h.video.fire("loadedmetadata");
  h.video.fire("seeked");
  h.video.deliver(4);
  assert.deepEqual(h.paints, [4]);
  assert.equal(h.video.muted, true);
});

test("a native pause during a seek is confirmed with the replacement picture", async t => {
  const h = setup(t, "browser");
  await h.play();
  const {player, video} = h;
  video.deliver(0);
  player.take();
  player.seek(10);
  video.fire("seeked");
  h.tick(.01);
  video.pause();
  video.fire("pause");
  assert.equal(player.state.seeking, true);
  assert.equal(player.take(), null);
  h.tick(.03);
  assert.equal(player.state.playing, false);
  assert.deepEqual(player.take(), {id:"a", status:"Paused", position:10, save:true});
  assert.deepEqual(h.paints, [0, 10]);
  await h.play();
  assert.equal(player.state.playing, true);
});

test("a held browser picture advances cues and saves, but time alone cannot confirm a seek", async t => {
  const h = setup(t, "browser");
  await h.play();
  const {player, video} = h;
  video.time(.1);
  assert.equal(player.state.opening, true);
  video.time(0);
  video.deliver(0);
  player.take();
  h.elapse(5.25);
  video.time(5.25);
  assert.deepEqual(player.take(), {id:"a", status:"Playing", position:5.25, save:true});
  assert.equal(h.caption, String(5.25 * us));
  assert.deepEqual(h.paints, [0]);
  player.seek(9);
  h.elapse(6.5);
  video.time(9);
  assert.equal(player.state.seeking, true);
  assert.equal(player.take(), null);
  assert.equal(h.caption, String(5.25 * us));
  video.fire("seeked");
  video.deliver(9);
  assert.equal(player.take().position, 9);
  player.pause();
  video.fire("pause");
  assert.equal(player.take().position, 9);
  h.elapse(12);
  video.time(10);
  assert.equal(player.take(), null);
  assert.equal(h.caption, String(9 * us));
});

test("resume on a held native picture confirms readable pixels without a new frame event", async t => {
  const h = setup(t, "browser");
  await h.play();
  const {player, video} = h;
  video.deliver(0);
  video.currentTime = 2;
  player.pause();
  video.fire("pause");
  assert.equal(player.take().status, "Paused");
  await h.play();
  assert.equal(player.state.playing, true);
  assert.deepEqual(h.paints, [0, 2]);
  assert.equal(player.take().position, 2);
  player.pause();
  video.fire("pause");
  const gate = Promise.withResolvers();
  video.play = () => { video.paused = false; return gate.promise; };
  await h.play();
  player.stop();
  assert.equal(player.take().position, 2);
  await h.play("b");
  h.video.deliver(0);
  gate.resolve();
  await gate.promise;
  assert.equal(player.take().id, "b");
  assert.deepEqual(h.paints, [0, 2, 0]);
});

for (const delivery of ["while seeking", "before seeked", "after seeked"]) {
  test("cold restore needs both a fresh frame and seeked, frame " + delivery, async t => {
    const h = setup(t, "browser");
    await h.play("a", 10);
    const {video, player} = h;
    assert.equal(video.mutedAtPlay, true);
    video.deliver(0);
    video.time(0);
    assert.deepEqual(h.paints, []);
    assert.equal(player.state.opening, true);
    assert.equal(player.take().position, 10);
    video.fire("loadedmetadata");
    video.seeking = true;
    video.readyState = 1;
    // Even the new callback can see the old zero frame during a seek.
    video.deliver(0);
    if (delivery === "while seeking") video.deliver(10);
    video.seeking = false;
    video.readyState = 4;
    if (delivery === "before seeked") video.deliver(10);
    if (delivery === "after seeked") video.fire("seeked");
    video.time(10);
    assert.deepEqual(h.paints, []);
    assert.equal(video.muted, true);
    assert.equal(player.state.opening, true);
    assert.equal(player.take(), null);
    if (delivery === "after seeked") video.deliver(10);
    else {
      video.fire("seeked");
      assert.deepEqual(h.paints, []);
      video.fire("loadeddata");
      h.tick(.01);
    }
    assert.equal(player.state.playing, true);
    assert.equal(player.take().position, 10);
    assert.deepEqual(h.paints, [10]);
    assert.equal(video.muted, false);
    assert.equal(h.reports.at(-1).presented, 1);
  });
}

for (const first of ["loadeddata", "seeked"]) {
  test("a held frame can start before the fractional restore time, first event " + first, async t => {
    const h = setup(t, "browser");
    await h.play("a", 10.25);
    const {video, player} = h;
    video.fire("loadedmetadata");
    video.seeking = true;
    video.readyState = 1;
    video.deliver(0);
    video.deliver(10);
    video.seeking = false;
    video.readyState = 4;
    video.fire(first);
    assert.equal(h.animation, undefined);
    video.fire(first === "loadeddata" ? "seeked" : "loadeddata");
    assert.equal(player.state.opening, true);
    assert.deepEqual(h.paints, []);
    assert.ok(h.animation);
    h.tick(.01);
    assert.deepEqual(h.paints, [10.25]);
    assert.equal(player.take().position, 10.25);
  });
}

test("a re-presented picture cannot move the clock back to its start after a seek", async t => {
  const h = setup(t, "browser");
  await h.play();
  const {video, player} = h;
  video.deliver(0);
  player.seek(10.25);
  video.fire("seeked");
  h.tick(.01);
  h.tick(.03);
  assert.equal(player.take().position, 10.25);
  video.currentTime = 10.28;
  video.deliver(10);
  assert.equal(h.caption, String(10.28 * us));
  assert.equal(player.take(), null);
  h.elapse(5.5);
  video.currentTime = 15.5;
  video.deliver(10);
  assert.deepEqual(player.take(), {id:"a", status:"Playing", position:15.5, save:true});
});

test("a pending resume cannot rewind a held frame or undo a subsequent pause", async t => {
  const h = setup(t, "browser");
  await h.play();
  const {video, player} = h;
  video.deliver(0);
  video.time(5.25);
  player.pause();
  video.fire("pause");
  assert.equal(player.take().position, 5.25);
  const gate = Promise.withResolvers();
  video.play = () => { video.paused = false; return gate.promise; };
  h.elapse(11);
  await h.play();
  video.deliver(0);
  assert.deepEqual(player.take(), {id:"a", status:"Playing", position:5.25, save:true});
  assert.equal(h.caption, String(5.25 * us));
  player.pause();
  video.fire("pause");
  assert.equal(player.take().status, "Paused");
  gate.reject(new DOMException("interrupted by pause", "AbortError"));
  await gate.promise.catch(() => {});
  await Promise.resolve();
  assert.equal(player.active, true);
  assert.equal(player.take(), null);
});

for (const switchMovie of [false, true]) {
  test("a queued first paint cannot duplicate a frame or reach another movie, switch " + switchMovie, async t => {
    const h = setup(t, "browser");
    await h.play("a", 10.25);
    const {video, player} = h;
    video.fire("loadedmetadata");
    video.seeking = true;
    video.deliver(10);
    video.seeking = false;
    video.fire("seeked");
    video.fire("loadeddata");
    const late = h.animation;
    assert.ok(late);
    if (switchMovie) {
      player.stop();
      assert.equal(h.animation, undefined);
      await h.play("b");
      h.video.deliver(0);
    } else video.deliver(10);
    late();
    assert.deepEqual(h.paints, [switchMovie ? 0 : 10.25]);
    assert.equal(player.take().id, switchMovie ? "b" : "a");
  });
}

test("an obsolete saved offset accepts the early frame only after metadata", async t => {
  const h = setup(t, "browser");
  await h.play("a", 20);
  assert.equal(h.video.mutedAtPlay, true);
  h.video.deliver(0);
  assert.deepEqual(h.paints, []);
  h.video.fire("loadedmetadata");
  assert.equal(h.player.state.playing, true);
  assert.equal(h.player.take().position, 0);
  assert.deepEqual(h.paints, [0]);
  assert.equal(h.video.muted, false);
});

test("restoring an offset retires the initial observer and stop retires its movie", async t => {
  const h = setup(t, "browser");
  await h.play("a", 4);
  const {video, player} = h;
  const late = video.deliver;
  video.fire("loadedmetadata");
  late(0);
  assert.equal(player.state.opening, true);
  video.fire("seeked");
  assert.equal(player.state.opening, true);
  video.deliver(4);
  assert.equal(player.state.playing, true);
  assert.equal(player.take().position, 4);
  const stale = video.deliver;
  player.stop();
  await h.play("b");
  assert.equal(h.video.mutedAtPlay, false);
  stale(5);
  assert.deepEqual(player.take(), {id:"b", status:"Opening video…", position:0, save:false});
  h.video.deliver(0);
  player.checkpoint();
  assert.equal(player.take().save, true);
  player.seek(20);
  assert.equal(player.take().status, "Video finished");
});

const picture = (pts, color) => ({
  type:"video", pts, width:1, height:1, bytes:new Uint8Array([color, 0, 0, 255]).buffer,
});

for (const engine of ["browser", "static"]) {
  test(engine + " rejects a failed seek immediately and lets the user retry", async t => {
    const h = setup(t, engine);
    await h.play();
    const detached = () => { throw Error("detached"); };
    if (engine === "browser") {
      h.video.currentTime = 1;
      h.video.deliver(1);
      Object.defineProperty(h.video, "currentTime", { get:() => 1, set:detached });
    } else {
      h.post({type:"ready", duration:8 * us, audio:false});
      h.post({type:"batch", packets:[picture(us, 34)]});
      h.tick(0);
      h.worker.postMessage = detached;
    }
    assert.equal(h.player.take().position, 1);
    assert.equal(h.player.seek(5), true);
    assert.equal(h.player.active, false);
    const failed = h.player.take();
    assert.match(failed.status, /Could not seek/);
    assert.equal(failed.position, 1);
    assert.equal(failed.save, true);
    await h.play("a", failed.position);
    assert.equal(h.player.state.opening, true);
    assert.equal(h.player.state.seeking, false);
  });

  for (const event of ["playing", "ended", "error", "write failure", "unpainted seek"]) {
    test(engine + " keeps the last accepted target across a playlist switch after " + event, async t => {
      const h = setup(t, engine);
      const writes = [];
      const {applyVideos, consumePlayback} = videoActions(h.player, (key, state) => {
        assert.equal(key, "videos.json");
        if (event === "write failure" && state.positions.a === 4) throw Error("out of space");
        writes.push([state.current, state.positions.a, state.positions.b]);
      });
      await h.play();
      if (engine === "browser") {
        h.video.duration = 15;
        h.video.deliver(0);
        h.elapse(14);
        h.video.time(14);
      } else {
        h.post({type:"ready", duration:15 * us, audio:false});
        h.post({type:"batch", packets:[{...picture(0, 7), end:15 * us}], done:event === "ended"});
        h.tick(0);
        h.tick(14);
      }
      let state = await consumePlayback({
        current:"a", playlist:[{id:"a"}, {id:"b"}], positions:{a:0, b:1}, subtitles:{},
      });
      assert.equal(state.positions.a, 14);
      if (engine === "browser") h.video.time(14.6);
      else h.elapse(14.6);

      // The media callback can finish while the Worker handles Back 10s.
      // Its queued poll runs only after the current application turn.
      const final = event === "ended" ? 0 : event === "unpainted seek" ? 14 : 14.6;
      if (event === "unpainted seek") {
        state = await applyVideos(state, {action:"video_seek", position:4});
        assert.equal(h.player.state.seeking, true);
        assert.equal(h.player.pending, false);
      } else if (event !== "playing") {
        if (engine === "browser") {
          if (event === "ended") {
            h.video.currentTime = h.video.duration;
            h.video.ended = true;
          }
          h.video.fire(event === "ended" ? "ended" : "error");
        } else if (event === "ended") h.tick(15);
        else h.post({type:"error", phase:"decode"});
        assert.equal(h.player.active, false);
        assert.equal(h.player.pending, true);
        await assert.rejects(applyVideos(state, {action:"video_seek", position:NaN}), /seek position/);
        assert.equal(h.player.pending, true);
        state = await applyVideos(state, {action:"video_seek", position:4});
        if (event === "write failure") {
          assert.match(state.status, /Could not save/);
          assert.equal(state.positions.a, final);
        } else assert.equal(state.positions.a, 4);
        if (event === "ended") state = await consumePlayback(state);
      }
      state = await applyVideos(state, {action:"video_next"});
      const accepted = event === "ended" || event === "error";
      const expected = accepted ? 4 : final;
      assert.equal(state.current, "b");
      assert.equal(state.positions.a, expected);
      assert.equal(h.player.pending, false);
      assert.deepEqual(writes, [
        ["a", 14, 1], ["a", final, 1], ...(accepted ? [["a", 4, 1]] : []), ["b", expected, 1],
      ]);
      const back = await applyVideos(state, {action:"video_previous"});
      assert.equal(back.current, "a");
      assert.equal(back.positions.a, expected);
    });
  }
}

test("a silent still keeps its clock and cues until the movie ends", async t => {
  const h = setup(t, "static");
  await h.play();
  h.post({type:"ready", duration:4 * us, audio:false});
  h.post({type:"batch", packets:[picture(0, 25)], done:true});
  h.tick(0);
  assert.equal(h.player.take().position, 0);
  h.tick(1.5);
  assert.equal(h.player.state.playing, true);
  assert.equal(h.player.take().position, 1.5);
  assert.equal(h.caption, String(1.5 * us));
  assert.deepEqual(h.paints, [25]);
  assert.equal(h.reports.at(-1).presented, 1);
  h.player.checkpoint();
  h.tick(3);
  assert.deepEqual(h.player.take(), {id:"a", status:"Playing", position:3, save:true});
  h.tick(4);
  assert.equal(h.player.take().status, "Video finished");
});

for (const [end, stored] of [[6 * us, 5.2], [us, .999999], [undefined, 0]]) {
  test("scheduled audio advances cues but saves within the picture ending at " + (end ?? "unknown"), async t => {
    const device = {
      state:"running", currentTime:0, async close() {},
      createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}}),
      createBuffer:(_, length, rate) => ({duration:length / rate, getChannelData:() => new Float32Array(length)}),
      createBufferSource:() => ({connect() {}, disconnect() {}, start() {}, stop() {}}),
    };
    const h = setup(t, "static", device);
    await h.play();
    h.post({type:"ready", duration:6 * us, audio:true});
    const sound = [0, 2, 4].map(time => ({
      type:"audio", pts:time * us, bytes:new Float32Array(2 * 48000 * 2).buffer,
    }));
    h.post({type:"batch", packets:[{...picture(0, 42), end}, ...sound], done:true});
    h.tick(0);
    assert.equal(h.player.take().position, 0);
    device.currentTime = 5.25;
    h.tick(5.25);
    assert.deepEqual(h.player.take(), {id:"a", status:"Playing", position:stored, save:true});
    assert.equal(h.caption, String(5.2 * us));
    assert.deepEqual(h.paints, [42]);
    h.player.checkpoint();
    assert.equal(h.player.take().position, stored);
    h.player.pause();
    assert.equal(h.player.take().position, stored);
    device.currentTime = 6;
    h.player.checkpoint();
    assert.equal(h.player.take().position, stored);
    await h.play();
    assert.equal(h.commands.at(-1).type, "seek");
    assert.equal(h.commands.at(-1).target, Math.round(stored * us));
  });
}

test("short Opus packets wait for a free audio source without closing the movie", async t => {
  const sources = [];
  const device = {
    state:"running", currentTime:0, async close() {},
    createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}}),
    createBuffer:(_, length, rate) => ({duration:length / rate, getChannelData:() => new Float32Array(length)}),
    createBufferSource:() => ({connect() {}, disconnect() {}, start() { sources.push(this); }, stop() {}}),
  };
  const h = setup(t, "static", device);
  await h.play();
  h.post({type:"ready", duration:us, audio:true});
  // A 2.5ms Opus frame is 120 samples per channel at 48 kHz.
  const packets = Array.from({length:257}, (_, i) => ({
    type:"audio", pts:i * 2500, bytes:new Float32Array(2 * 120).buffer,
  }));
  packets.unshift({...picture(0, 7), end:us});
  function deliver() {
    const batch = packets.splice(0, 16);
    h.post({type:"batch", packets:batch, done:!packets.length});
  }
  // A fast decoder can fill the prebuffer before the first animation tick.
  for (let i = 0; i < 4; i++) deliver();
  assert.equal(h.commands.filter(command => command.type === "pull").length, 4);
  h.tick(0);
  assert.equal(sources.length, 63);
  while (packets.length) deliver();
  assert.equal(h.player.state.playing, true);
  assert.equal(sources.length, 256);
  device.currentTime = .053;
  sources[0].onended();
  h.tick(.053);
  assert.equal(sources.length, 257);
});

test("a sparse video holds a late audio track until it can be scheduled", async t => {
  const starts = [];
  const device = {
    state:"running", currentTime:0, async close() {},
    createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}}),
    createBuffer:(_, length, rate) => ({duration:length / rate, getChannelData:() => new Float32Array(length)}),
    createBufferSource:() => ({connect() {}, disconnect() {}, start(at) { starts.push(at); }, stop() {}}),
  };
  const h = setup(t, "static", device);
  await h.play();
  h.post({type:"ready", duration:8 * us, audio:true});
  const sound = [6.5, 6.625].map(time => ({
    type:"audio", pts:time * us, bytes:new Float32Array(2 * 6000).buffer,
  }));
  h.post({type:"batch", packets:[{...picture(0, 42), end:us}, ...sound], done:true});
  h.tick(0);
  assert.deepEqual(h.paints, [42]);
  assert.deepEqual(starts, []);
  device.currentTime = 1.3;
  h.tick(1.3);
  assert.equal(h.caption, String(1.25 * us));
  assert.equal(h.player.take().position, .999999);
  assert.deepEqual(starts, []);
  device.currentTime = 2;
  h.tick(2);
  assert.deepEqual(starts, [6.55, 6.675]);
  device.currentTime = 6.6;
  h.tick(6.6);
  assert.equal(h.player.state.playing, true);
  assert.equal(h.caption, String(6.55 * us));
  assert.equal(starts.length, 2);
});

test("sound outside the declared duration cannot hold a finished movie open", async t => {
  const device = {
    state:"running", currentTime:0, async close() {},
    createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}}),
  };
  const h = setup(t, "static", device);
  await h.play();
  h.post({type:"ready", duration:2 * us, audio:true});
  const sound = {type:"audio", pts:9 * us, bytes:new Float32Array(2 * 6000).buffer};
  h.post({type:"batch", packets:[{...picture(0, 42), end:2 * us}, sound], done:true});
  h.tick(0);
  assert.deepEqual(h.paints, [42]);
  device.currentTime = 2.1;
  h.tick(2.1);
  assert.equal(h.player.take().status, "Video finished");
  assert.equal(h.reports.at(-1).samples, 0);
});

test("a long picture still plays to its end without an audio device", async t => {
  const h = setup(t, "static");
  await h.play();
  h.post({type:"ready", duration:9 * us, audio:true});
  h.post({type:"batch", packets:[{...picture(0, 17), end:6 * us}], done:true});
  h.tick(0);
  assert.equal(h.player.state.audio_missing, true);
  h.tick(5.25);
  assert.deepEqual(h.player.take(), {id:"a", status:"Playing", position:5.25, save:true});
  assert.equal(h.caption, String(5.25 * us));
  assert.deepEqual(h.paints, [17]);
  h.tick(6);
  assert.deepEqual(h.player.take(), {id:"a", status:"Video finished", position:0, save:true});
});

test("an unknown picture duration keeps the muted tail bound without inventing a checkpoint", async t => {
  const h = setup(t, "static");
  await h.play();
  h.post({type:"ready", duration:9 * us, audio:true});
  h.post({type:"batch", packets:[{...picture(0, 18), end:0}], done:true});
  h.tick(0);
  assert.equal(h.player.state.playing, true);
  h.elapse(.5);
  h.player.checkpoint();
  assert.equal(h.player.take().position, 0);
  h.tick(1);
  assert.equal(h.player.take().status, "Video finished");
});

test("a navigation checkpoint cannot run past a frame before the next draw", async t => {
  const h = setup(t, "static");
  await h.play();
  h.post({type:"ready", duration:9 * us, audio:true});
  h.post({type:"batch", packets:[{...picture(0, 23), end:us}, picture(us, 31)]});
  h.tick(0);
  h.elapse(2);
  h.player.stop();
  assert.deepEqual(h.player.take(), {id:"a", status:"Paused", position:.999999, save:true});
  assert.deepEqual(h.paints, [23]);
});

test("a failed seek and in-flight checkpoint keep the last published position", async t => {
  const h = setup(t, "static");
  await h.play();
  h.post({type:"ready", duration:4 * us, audio:true});
  h.post({type:"batch", packets:[{...picture(0, 16), end:1.5 * us}, {...picture(1.5 * us, 32), end:2 * us}]});
  h.tick(0);
  h.tick(1.5);
  const before = h.player.take();
  assert.equal(before.position, 1.5);
  h.tick(1.9);
  assert.deepEqual(h.paints, [16, 32]);
  assert.equal(h.player.take(), null);
  h.player.seek(3);
  h.player.checkpoint();
  assert.equal(h.player.take().position, before.position);
  h.post({type:"batch", epoch:2, packets:[], done:true});
  h.tick(2);
  const failed = h.player.take();
  assert.match(failed.status, /No playable video frame/);
  assert.equal(failed.position, before.position);
  assert.equal(failed.save, true);
});

test("a paused decoder rejects outstanding packets and pulls only the requested still", async t => {
  const h = setup(t, "static");
  await h.play();
  assert.throws(() => h.player.seek(2), /Wait/);
  assert.throws(() => h.player.pause(), /No video/);
  h.post({type:"ready", duration:8 * us, audio:true});
  h.post({type:"batch", packets:[picture(0, 0)]});
  h.tick(0);
  assert.equal(h.player.state.audio_missing, true);
  h.player.pause();
  h.post({type:"batch", packets:[picture(us, 1)]});
  h.player.checkpoint();
  assert.equal(h.reports.at(-1).decoded, 1);
  h.player.seek(3);
  h.post({type:"continue", epoch:2});
  const count = h.commands.length;
  h.post({type:"batch", epoch:2, packets:[picture(3 * us, 3)]});
  assert.equal(h.commands.length, count);
  h.tick(1);
  assert.deepEqual(h.paints, [0, 3]);
  assert.equal(h.player.take().position, 3);
  assert.equal(h.player.state.playing, false);
  h.player.seek(7);
  h.post({type:"continue", epoch:3});
  h.post({type:"batch", epoch:3, packets:[], done:true});
  h.tick(2);
  assert.equal(h.player.active, false);
  const failed = h.player.take();
  assert.equal(failed.position, 3);
  assert.match(failed.status, /No playable video frame/);
});

test("a terminal error during a seek retires its Worker, but cannot stop a retry", async t => {
  const h = setup(t, "static");
  await h.play();
  h.post({type:"error", phase:"engine"});
  assert.match(h.player.take().status, /Repair the Web package/);
  await h.play();
  const failed = h.worker.onmessage;
  h.post({type:"ready", duration:8 * us, audio:false});
  h.post({type:"batch", packets:[picture(0, 1)]});
  h.tick(0);
  h.player.seek(2);
  h.post({type:"batch", packets:[picture(us, 2)]});
  assert.equal(h.player.state.seeking, true);
  // The Worker retires immediately after a failed pull from the prior epoch.
  h.post({type:"error", phase:"decode"});
  assert.equal(h.player.active, false);
  assert.match(h.player.take().status, /Cannot decode/);
  await h.play();
  failed({data:{type:"error", phase:"decode", epoch:1}});
  h.post({type:"ready", duration:8 * us, audio:false});
  h.post({type:"batch", packets:[picture(0, 3)]});
  h.tick(1);
  assert.equal(h.player.state.playing, true);
  assert.deepEqual(h.paints, [1, 3]);
});

for (const failure of ["decode", "audio"]) {
  test("static " + failure + " failure retires the picture, scheduled sound and late packets", async t => {
    let mounted = false, started = 0, stopped = 0, disconnected = 0, closed = 0;
    const device = {
      state:"running", currentTime:0, async close() { closed++; },
      createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}}),
      createBuffer(_, length, rate) {
        if (started) throw Error("audio unavailable");
        return {duration:length / rate, getChannelData:() => new Float32Array(length)};
      },
      createBufferSource:() => ({
        connect() {}, start() { started++; }, stop() { stopped++; }, disconnect() { disconnected++; },
      }),
    };
    const h = setup(t, "static", device);
    document.body.appendChild = plane => {
      mounted = true;
      plane.remove = () => { mounted = false; };
    };
    const sound = {type:"audio", pts:0, bytes:new Float32Array(2 * 6000).buffer};
    await h.play();
    h.post({type:"ready", duration:8 * us, audio:true});
    h.post({type:"batch", packets:[{...picture(0, 7), end:us}, sound], done:false});
    h.tick(0);
    assert.equal(mounted, true);
    assert.equal(started, 1);
    assert.equal(h.player.take().status, "Playing");
    const latePacket = h.worker.onmessage, lateTick = h.animation;
    if (failure === "decode") h.post({type:"error", phase:"decode"});
    else h.post({type:"batch", packets:[{...sound, pts:125000}], done:false});
    assert.equal(h.player.active, false);
    assert.equal(mounted, false);
    assert.equal(h.animation, undefined);
    assert.deepEqual([stopped, disconnected, closed], [1, 1, 1]);
    const failed = h.player.take();
    assert.match(failed.status, /Cannot decode/);
    assert.equal(failed.save, true);
    latePacket({data:{type:"batch", epoch:1, packets:[picture(us, 8), sound]}});
    lateTick();
    h.player.stop();
    h.player.close();
    assert.equal(h.player.take(), null);
    assert.deepEqual(h.paints, [7]);
    assert.deepEqual([started, stopped, disconnected, closed], [1, 1, 1, 1]);
    assert.equal(h.commands.filter(command => command.type === "close").length, 1);
  });
}

test("cancelling a pending audio resume closes the decoder before any open", async t => {
  const gate = Promise.withResolvers();
  let closes = 0;
  const h = setup(t, "static", {
    state:"suspended", currentTime:0, createAnalyser:() => ({connect() {}, disconnect() {}}),
    resume:() => gate.promise, async close() { closes++; },
  });
  await h.play();
  assert.equal(h.player.state.opening, true);
  assert.throws(() => h.player.pause(), /No video/);
  assert.throws(() => h.player.seek(4), /Wait/);
  assert.deepEqual(h.commands, []);
  h.player.revoke();
  gate.resolve();
  await gate.promise;
  await Promise.resolve();
  assert.equal(closes, 1);
  assert.deepEqual(h.commands.map(command => command.type), ["close"]);
  assert.equal(h.player.active, false);
  assert.match(h.player.take().status, /revoked/);
});

for (const state of ["suspended", "interrupted"]) {
  test("a paused seek keeps " + state + " audio available for the next Play", async t => {
    let starts = 0, resumes = 0, closes = 0;
    const device = {
      state:"running", currentTime:0, async close() { closes++; },
      async resume() { resumes++; this.state = "running"; },
      createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}}),
      createBuffer:(_, length, rate) => ({duration:length / rate, getChannelData:() => new Float32Array(length)}),
      createBufferSource:() => ({connect() {}, disconnect() {}, start() { starts++; }, stop() {}}),
    };
    const h = setup(t, "static", device);
    const sound = pts => ({type:"audio", pts, bytes:new Float32Array(2 * 6000).buffer});
    await h.play();
    h.post({type:"ready", duration:8 * us, audio:true});
    h.post({type:"batch", packets:[sound(0), picture(0, 1)]});
    h.tick(0);
    h.player.pause();
    device.state = state;
    h.player.seek(3);
    h.post({type:"continue", epoch:2});
    h.post({type:"batch", epoch:2, packets:[sound(3 * us), picture(3 * us, 2)]});
    h.tick(1);
    assert.deepEqual([starts, resumes, closes], [1, 0, 0]);
    assert.equal(h.player.take().position, 3);
    await h.play();
    await Promise.resolve();
    assert.equal(h.commands.at(-1).target, 3 * us);
    h.post({type:"continue", epoch:3});
    h.post({type:"batch", epoch:3, packets:[sound(3 * us), picture(3 * us, 3)]});
    h.tick(2);
    assert.deepEqual([starts, resumes, closes], [2, 1, 0]);
    assert.equal(h.player.state.audio_missing, false);
    assert.deepEqual(h.paints, [1, 2, 3]);
  });
}

test("resuming a silent still never waits for an unused audio device", async t => {
  let closed = 0, resumed = 0;
  const device = {
    state:"running", currentTime:0, createAnalyser:() => ({connect() {}, disconnect() {}}),
    resume() { resumed++; return new Promise(() => {}); },
    async close() { closed++; },
  };
  const h = setup(t, "static", device);
  await h.play();
  h.post({type:"ready", duration:4 * us, audio:false});
  const still = {...picture(0, 25), end:4 * us};
  h.post({type:"batch", packets:[still], done:true});
  h.tick(0);
  h.elapse(1);
  device.currentTime = 1.05;
  h.player.pause();
  assert.deepEqual(h.player.take(), {id:"a", status:"Paused", position:1, save:true});
  device.state = "suspended";
  await h.play();
  assert.equal(h.commands.at(-1).type, "seek");
  assert.equal(h.commands.at(-1).target, us);
  assert.deepEqual([closed, resumed], [1, 0]);
  h.post({type:"continue", epoch:2});
  h.post({type:"batch", epoch:2, packets:[{...still, pts:us}], done:true});
  h.tick(1);
  h.tick(2.5);
  assert.equal(h.player.take().position, 2.5);
  assert.equal(h.caption, String(2.5 * us));
  assert.equal(h.player.state.audio_missing, false);
  h.tick(4);
  assert.deepEqual(h.player.take(), {id:"a", status:"Video finished", position:0, save:true});
  assert.equal(closed, 1);
});

test("a delayed audio resume cannot restart pulls from the paused epoch", async t => {
  const gate = Promise.withResolvers();
  const device = {
    state:"running", currentTime:0, createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}}),
    resume:() => gate.promise, async close() {},
  };
  const h = setup(t, "static", device);
  await h.play();
  h.post({type:"ready", duration:8 * us, audio:true});
  h.post({type:"batch", packets:[picture(0, 9)]});
  h.tick(0);
  h.tick(.25); // Allow audio preroll to expire while a pull is outstanding.
  h.player.pause();
  device.state = "suspended";
  const count = h.commands.length;
  await h.play();
  h.post({type:"batch", packets:[picture(us, 1)]});
  assert.equal(h.commands.length, count);
  device.state = "running";
  gate.resolve();
  await gate.promise;
  await Promise.resolve();
  assert.equal(h.commands.at(-1).type, "seek");
  assert.equal(h.commands.at(-1).epoch, 2);
  h.post({type:"continue", epoch:2});
  h.post({type:"batch", epoch:2, packets:[picture(0, 7)]});
  h.tick(1);
  h.tick(1.25);
  assert.equal(h.player.state.playing, true);
  assert.deepEqual(h.paints, [9, 7]);
});

for (const restored of [false, true]) {
  test("an unpainted seek to the last instant cannot erase progress, restore " + restored, async t => {
    const h = setup(t, "browser");
    const writes = [];
    const {applyVideos, consumePlayback} = videoActions(h.player, (key, state) => {
      assert.equal(key, "videos.json");
      writes.push(state.positions.a);
    });
    const target = 19.99;
    const saved = restored ? target : 9.99;
    let state = {current:"a", playlist:[{id:"a"}, {id:"b"}], positions:{a:saved, b:2}, subtitles:{}};
    await h.play("a", restored ? saved : 0);
    if (restored) h.video.fire("loadedmetadata");
    else {
      h.video.deliver(0);
      h.elapse(10);
      h.video.time(saved);
    }
    state = await consumePlayback(state);
    if (!restored) {
      h.video.time(10.4);
      state = await applyVideos(state, {action:"video_seek", position:target});
    }
    // The remaining 10 ms can elapse before the next compositor turn.
    h.video.fire("seeked");
    h.video.currentTime = h.video.duration;
    h.video.ended = h.video.paused = true;
    h.video.fire("ended");
    state = await consumePlayback(state);
    assert.equal(h.player.active, false);
    assert.equal(state.positions.a, saved);
    assert.match(state.status, /No playable video frame/);
    assert.equal(writes.at(-1), saved);
    state = await applyVideos(state, {action:"video_next"});
    assert.equal(state.current, "b");
    state = await applyVideos(state, {action:"video_previous"});
    assert.equal(state.positions.a, saved);
    assert.ok(writes.every(position => position === saved));
  });
}

for (const paused of [true, false]) {
  test("a forward seek beyond the browser movie presents the last picture, paused " + paused, async t => {
    const h = setup(t, "browser");
    const {player} = h;
    await h.play();
    const {video} = h;
    video.currentTime = 11;
    video.deliver(11);
    if (paused) {
      player.pause();
      video.fire("pause");
    }
    player.take();
    player.seek(21);
    assert.equal(player.state.seeking, true);
    assert.equal(video.currentTime, 19.999999);
    // Chromium can report ended before the sought picture reaches the canvas.
    video.ended = video.paused = true;
    video.fire("seeked");
    if (!paused) video.fire("ended");
    h.tick(.01);
    assert.equal(player.take(), null);
    h.tick(.02);
    assert.deepEqual(h.paints, [11, 19.999999]);
    assert.deepEqual(player.take(), {id:"a", status:paused ? "Paused" : "Playing", position:19.999999, save:true});
    if (paused) await h.play();
    else h.tick(.03);
    assert.deepEqual(player.take(), {id:"a", status:"Video finished", position:0, save:true});
  });
}

for (const [from, target] of [[1, 8], [8, 1]]) {
  test("a stale native picture cannot confirm a seek from " + from + " to " + target, async t => {
    const h = setup(t, "browser");
    await h.play();
    h.video.currentTime = from;
    h.video.deliver(from);
    h.player.take();
    const previous = globalThis.VideoFrame;
    let start = from, closed = 0;
    globalThis.VideoFrame = class {
      timestamp = start * us;
      duration = us;
      close() { closed++; }
    };
    t.after(() => { if (previous) globalThis.VideoFrame = previous; else delete globalThis.VideoFrame; });
    h.player.seek(target);
    h.video.fire("seeked");
    h.tick(.01);
    h.tick(.02);
    assert.equal(h.player.take(), null);
    assert.equal(h.video.muted, true);
    assert.deepEqual(h.paints, [from]);
    start = target - .5;
    h.tick(.03);
    h.tick(.04);
    assert.equal(h.player.take().position, target);
    assert.equal(h.video.muted, false);
    assert.deepEqual(h.paints, [from, target]);
    assert.equal(closed, 2);
  });
}

for (const paused of [true, false]) {
  test("a gap at the seek target stops compositor polling, paused " + paused, async t => {
    const h = setup(t, "browser");
    await h.play();
    h.video.currentTime = 3;
    h.video.deliver(3);
    if (paused) {
      h.player.pause();
      h.video.fire("pause");
    }
    h.player.take();
    const previous = globalThis.VideoFrame;
    let start = 7;
    globalThis.VideoFrame = class {
      timestamp = start * us;
      duration = us;
      close() {}
    };
    t.after(() => { if (previous) globalThis.VideoFrame = previous; else delete globalThis.VideoFrame; });
    h.player.seek(8);
    h.video.fire("seeked");
    h.tick(.01);
    h.tick(.02);
    h.tick(.03);
    const lastPaint = h.animation;
    h.tick(.04);
    assert.equal(h.animation, lastPaint);
    assert.deepEqual(h.paints, [3]);
    if (paused) {
      const sample = h.player.take();
      assert.equal(h.player.active, false);
      assert.match(sample.status, /No playable video frame/);
      assert.equal(sample.position, 3);
    } else {
      assert.equal(h.player.take(), null);
      h.video.currentTime = start = 8.5;
      h.video.deliver(start);
      assert.equal(h.player.take().position, 8.5);
      assert.equal(h.video.muted, false);
    }
  });
}

test("a picture ending before an audio-only tail cannot confirm a forward seek", async t => {
  const h = setup(t, "browser");
  await h.play();
  h.video.currentTime = 11;
  h.video.deliver(11);
  h.player.take();
  let closed = 0;
  const previous = globalThis.VideoFrame;
  globalThis.VideoFrame = class {
    timestamp = 11 * us;
    duration = 6 * us;
    close() { closed++; }
  };
  t.after(() => { if (previous) globalThis.VideoFrame = previous; else delete globalThis.VideoFrame; });
  h.player.seek(21);
  h.video.fire("seeked");
  h.tick(.01);
  h.tick(.02);
  const sample = h.player.take();
  assert.match(sample.status, /No playable video frame/);
  assert.equal(sample.position, 11);
  assert.equal(closed, 1);
  assert.deepEqual(h.paints, [11]);
});

test("a queued ending cannot retire a native movie that has sought away", async t => {
  const h = setup(t, "browser");
  await h.play();
  h.video.deliver(0);
  h.player.take();
  h.player.seek(2);
  h.video.fire("ended");
  assert.equal(h.player.state.seeking, true);
  assert.equal(h.player.take(), null);
  h.video.fire("seeked");
  h.video.deliver(2);
  assert.deepEqual(h.player.take(), {id:"a", status:"Playing", position:2, save:true});
  h.video.ended = true;
  h.video.fire("ended");
  assert.deepEqual(h.player.take(), {id:"a", status:"Video finished", position:0, save:true});
});

test("a detached video still releases its object URL when cancellation and DOM cleanup fail", async t => {
  const h = setup(t, "browser");
  const released = [];
  const revoke = URL.revokeObjectURL.bind(URL);
  t.mock.method(URL, "revokeObjectURL", url => { released.push(url); revoke(url); });
  await h.play();
  const {video} = h;
  video.deliver(0);
  const late = video.deliver;
  const detached = () => { throw Error("detached"); };
  video.cancelVideoFrameCallback = video.removeAttribute = video.remove = detached;
  h.player.stop();
  assert.deepEqual(released, [video.src]);
  assert.equal(video.paused, true);
  late(1);
  assert.deepEqual(h.paints, [0]);
});

test("losing clock and media reporting during shutdown preserves progress and releases the plane", async t => {
  const h = setup(t, "browser");
  let removed = 0, detached = 0;
  document.body.appendChild = plane => { plane.remove = () => removed++; };
  await h.play();
  h.video.deliver(0);
  h.elapse(5);
  h.video.time(5);
  assert.equal(h.player.take().position, 5);
  const lost = () => { throw Error("output lost"); };
  Object.defineProperty(h.video, "currentTime", {get:lost});
  h.media.report = lost;
  h.video.load = lost;
  h.video.remove = () => detached++;
  h.player.stop();
  assert.deepEqual([h.video.paused, detached, removed], [true, 1, 1]);
  assert.deepEqual(h.player.take(), {id:"a", status:"Paused", position:5, save:true});
  await h.play("b");
  h.video.deliver(0);
  assert.equal(h.player.take().status, "Playing");
});

// Keep the resume promise unsettled across revocation or the 3s cutoff.
for (const revoked of [false, true]) {
  test("opening with stalled audio releases the wait on " + (revoked ? "revoke" : "timeout"), async t => {
    const timers = new Map();
    t.mock.method(globalThis, "setTimeout", (run, delay, ...args) => {
      timers.set(delay, () => run(...args));
      return delay;
    });
    t.mock.method(globalThis, "clearTimeout", delay => timers.delete(delay));
    const gate = Promise.withResolvers();
    let closed = 0;
    const device = {
      state:"suspended", currentTime:0, createAnalyser:() => ({connect() {}, disconnect() {}}),
      resume:() => gate.promise, async close() { closed++; },
    };
    const h = setup(t, "static", device);
    await h.play();
    assert.ok(timers.has(3000));
    if (revoked) h.player.revoke();
    else timers.get(3000)();
    await new Promise(setImmediate);
    assert.equal(timers.has(3000), false);
    assert.equal(closed, 1);
    device.state = "running";
    gate.resolve();
    await new Promise(setImmediate);
    assert.deepEqual(h.commands.map(command => command.type), [revoked ? "close" : "open"]);
    if (revoked) {
      assert.equal(h.player.supported, false);
      assert.match(h.player.take().status, /revoked/);
    } else {
      h.post({type:"ready", duration:8 * us, audio:true});
      h.post({type:"batch", packets:[{...picture(0, 11), end:4 * us}]});
      h.tick(0);
      assert.equal(h.player.state.audio_missing, true);
      assert.deepEqual(h.paints, [11]);
    }
  });
}

test("a packet after audio loss cannot refill the old graph before the next animation tick", async t => {
  let started = 0, stopped = 0, closed = 0;
  const device = {
    state:"running", currentTime:0, async close() { closed++; },
    createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}}),
    createBuffer:(_, length, rate) => ({duration:length / rate, getChannelData:() => new Float32Array(length)}),
    createBufferSource:() => ({
      connect() {}, start() { started++; }, stop() { stopped++; }, disconnect() {},
    }),
  };
  const h = setup(t, "static", device);
  await h.play();
  const sound = {type:"audio", pts:0, bytes:new Float32Array(2 * 6000).buffer};
  h.post({type:"ready", duration:8 * us, audio:true});
  h.post({type:"batch", packets:[{...picture(0, 31), end:5 * us}, sound]});
  h.tick(0);
  assert.equal(started, 1);
  device.currentTime = .15;
  device.state = "interrupted";
  h.elapse(2);
  h.post({type:"batch", packets:[{...sound, pts:125000}]});
  assert.deepEqual([started, stopped, closed], [1, 1, 1]);
  assert.equal(h.player.state.audio_missing, true);
  h.tick(3);
  assert.equal(h.player.take().position, 1.1);
  assert.equal(h.caption, String(1.1 * us));
});

test("one detached audio node cannot strand the other sources or stop silent playback", async t => {
  const sources = [], stopped = [], disconnected = [];
  let closed = 0;
  const detached = () => { throw Error("output detached"); };
  const device = {
    state:"running", currentTime:0, async close() { closed++; },
    createAnalyser:() => ({connect() {}, disconnect:detached, getFloatTimeDomainData() {}}),
    createBuffer:(_, length, rate) => ({duration:length / rate, getChannelData:() => new Float32Array(length)}),
    createBufferSource() {
      const index = sources.length;
      const item = {
        connect() {}, start() {},
        stop() { stopped.push(index); if (index === 1) detached(); },
        disconnect() { disconnected.push(index); if (index !== 2) detached(); },
      };
      sources.push(item);
      return item;
    },
  };
  const h = setup(t, "static", device);
  await h.play();
  const sound = [0, 125000, 250000].map(pts => ({type:"audio", pts, bytes:new Float32Array(2 * 6000).buffer}));
  h.post({type:"ready", duration:8 * us, audio:true});
  h.post({type:"batch", packets:[{...picture(0, 31), end:5 * us}, ...sound]});
  h.tick(0);
  sources[0].onended();
  device.state = "interrupted";
  h.tick(.2);
  assert.deepEqual(stopped, [1, 2]);
  assert.deepEqual(disconnected, [0, 1, 2]);
  assert.equal(h.player.state.audio_missing, true);
  h.player.seek(3);
  h.post({type:"batch", epoch:2, packets:[picture(3 * us, 32)]});
  h.tick(.4);
  assert.deepEqual(h.paints, [31, 32]);
  assert.equal(h.player.take().position, 3);
  h.player.stop();
  assert.equal(closed, 1);
});

for (const engine of ["browser", "static"]) {
  test(engine + " requires a drawable canvas before starting the decoder and permits retry", async t => {
    const h = setup(t, engine);
    const create = document.createElement, probe = h.video;
    document.createElement = tag => {
      const element = create(tag);
      if (tag === "canvas") element.getContext = () => null;
      return element;
    };
    await assert.rejects(h.play(), /Unable to start/);
    assert.equal(h.player.active, false);
    assert.equal(h.player.take(), null);
    assert.equal(h.video, probe);
    assert.equal(h.worker, undefined);
    document.createElement = create;
    await h.play();
    assert.equal(h.player.active, true);
    if (engine === "static") assert.equal(h.commands.at(-1).type, "open");
    else assert.equal(h.video.paused, false);
  });
}

test("a failed source start disconnects the entire scheduled batch", async t => {
  const released = [];
  let created = 0, closed = 0;
  const h = setup(t, "static", {
    state:"running", currentTime:0, async close() { closed++; },
    createAnalyser:() => ({connect() {}, disconnect() {}}),
    createBuffer:(_, size, rate) => ({duration:size / rate, getChannelData:() => new Float32Array(size)}),
    createBufferSource() {
      const id = ++created;
      return {
        connect() {}, start() { if (id === 2) throw Error("output lost"); },
        stop() { if (id === 2) throw Error("not started"); },
        disconnect() { released.push(id); },
      };
    },
  });
  await h.play();
  const sound = [0, 125000].map(pts => ({type:"audio", pts, bytes:new Float32Array(2 * 6000).buffer}));
  h.post({type:"ready", duration:8 * us, audio:true});
  h.post({type:"batch", packets:[picture(0, 31), ...sound]});
  h.tick(0);
  assert.equal(h.player.active, false);
  assert.match(h.player.take().status, /Cannot decode/);
  assert.deepEqual(released, [1, 2]);
  assert.equal(closed, 1);
  assert.equal(h.commands.at(-1).type, "close");
});

test("a failed close message cannot strand the decoder or block a new movie", async t => {
  const h = setup(t, "static");
  await h.play();
  let terminated = 0;
  h.worker.postMessage = () => { throw Error("detached"); };
  h.worker.terminate = () => terminated++;
  h.player.stop();
  assert.equal(terminated, 1);
  assert.equal(h.player.active, false);
  await h.play("b");
  assert.equal(h.commands.at(-1).type, "open");
  assert.equal(h.player.take().id, "b");
});

const mediaWorker = readFileSync(new URL("../../platforms/web/cavetto-video-worker.js", import.meta.url), "utf8");
const workerBody = mediaWorker.slice(mediaWorker.indexOf("const MAX_FILE"));

// The decoder's output slot is reused on every read. Transfer the real
// buffers across the fixture boundary so a second use would see a detach.
async function packetStream(packets) {
  const self = {close() {}};
  const memory = new WebAssembly.Memory({initial:1});
  let current, reply;
  const reactor = {
    memory, _initialize() {}, cv_open:() => 1, cv_close() {}, cv_duration_us:() => 10 * us,
    cv_has_audio:() => 1, cv_seek() { current = undefined; return 0; },
    cv_next() {
      current = packets.shift();
      if (!current) return 0;
      new Uint8Array(memory.buffer, 16, current.length).fill(current.pts);
      return current.kind;
    },
    cv_data:() => 16, cv_len:() => current.length, cv_pts_us:() => current.pts,
    cv_width:() => current.length / 4, cv_height:() => 1, cv_video_end_us:() => current.pts + 1,
  };
  vm.runInNewContext(workerBody, {
    self, AbortController, Blob, FileReaderSync:class {}, fetch:async () => ({ok:true}),
    WebAssembly:{compileStreaming() {}}, verifyVideoReactor() {}, instantiateWasi:async () => ({exports:reactor}),
    postMessage(data, transfer = []) {
      reply = structuredClone(data, {transfer});
      assert.ok(transfer.every(buffer => buffer.byteLength === 0));
    },
  });
  async function send(data) {
    reply = undefined;
    await self.onmessage({data});
    return reply;
  }
  assert.equal((await send({type:"open", epoch:1, blob:new Blob(["fixture"]), target:0})).type, "ready");
  return {send, pull:(bytes, epoch = 1) => send({type:"pull", epoch, credit:{frames:8, bytes}})};
}

test("a media batch defers the first packet beyond credit without skipping or duplicating it", async () => {
  const {pull} = await packetStream([
    {kind:2, length:8, pts:1}, {kind:1, length:12, pts:2}, {kind:1, length:12, pts:3},
  ]);
  const first = await pull(16);
  assert.deepEqual(first.packets.map(packet => packet.type), ["audio"]);
  assert.equal(first.nextBytes, 12);
  assert.equal(first.done, false);
  const short = await pull(8);
  assert.deepEqual(short.packets, []);
  assert.equal(short.nextBytes, 12);
  const exact = await pull(12);
  assert.equal(exact.packets.length, 1);
  assert.equal(exact.packets[0].end, 3);
  const last = await pull(16);
  assert.equal(last.done, true);
  assert.deepEqual([first, exact, last].map(batch => new Uint8Array(batch.packets[0].bytes)[0]), [1, 2, 3]);
});

test("a seek discards a borrowed decoder packet before reading the new epoch", async () => {
  const {pull, send} = await packetStream([{kind:1, length:12, pts:1}, {kind:1, length:12, pts:2}]);
  assert.equal((await pull(8)).nextBytes, 12);
  assert.equal((await send({type:"seek", target:2, epoch:2})).type, "continue");
  const batch = await pull(32, 2);
  assert.deepEqual(batch.packets.map(packet => packet.pts), [2]);
  assert.equal(batch.done, true);
});

test("a full picture queue waits for a draw instead of polling or waiting for more audio", async t => {
  const h = setup(t, "static", {state:"running", currentTime:0, async close() {},
    createAnalyser:() => ({connect() {}, disconnect() {}, getFloatTimeDomainData() {}})});
  await h.play();
  h.post({type:"ready", duration:5 * us, audio:true});
  const frame = {type:"video", pts:0, width:3840, height:2160, bytes:new ArrayBuffer(3840 * 2160 * 4)};
  h.post({type:"batch", packets:[frame], nextBytes:frame.bytes.byteLength});
  assert.deepEqual(h.commands.map(command => command.type), ["open", "pull"]);
  h.tick(0);
  assert.equal(h.paints.length, 1);
  assert.equal(h.commands.length, 3);
  assert.equal(h.commands.at(-1).credit.bytes, 32 << 20);
});

test("closing a media Worker during download aborts the fetch and discards a late response", async () => {
  const response = Promise.withResolvers();
  const sent = [];
  let signal, closed = 0, compiled = 0;
  const self = {close() { closed++; }};
  vm.runInNewContext(workerBody, {
    self, AbortController, Blob, FileReaderSync:class {}, postMessage:value => sent.push(value),
    fetch:(_url, options) => { signal = options.signal; return response.promise; },
    WebAssembly:{compileStreaming() { compiled++; }},
  });
  const opening = self.onmessage({data:{type:"open", epoch:1, blob:new Blob(["fixture"]), target:0}});
  await self.onmessage({data:{type:"close"}});
  response.resolve({ok:true});
  await opening;
  assert.equal(closed, 1);
  assert.equal(compiled, 0);
  assert.equal(signal.aborted, true);
  assert.deepEqual(sent, []);
});
