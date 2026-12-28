// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
// Drive the real controller and decoders with explicitly ordered platform
// callbacks. run-web-video-checkpoint.py checks decoded pixels in Chromium.
import assert from "node:assert/strict";
import test from "node:test";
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
      requestVideoFrameCallback(fn) {
        const presentedFrames = ++serial;
        this.deliver = mediaTime => fn(0, {presentedFrames, mediaTime});
        return presentedFrames;
      },
      cancelVideoFrameCallback(id) { if (id === serial) this.deliver = undefined; },
      play() { this.paused = false; },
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
  const player = createBrowserPlayer({
    engine, owner:7, wake() {}, open:async () => new Blob(["fixture"]),
    media:{
      supported:true, frame:() => frame, report:report => reports.push(report),
      captions:class { text_at(pts) { return String(pts); } free() {} },
    },
  });
  t.after(() => {
    player.close();
    for (const key of Object.keys(platform)) delete globalThis[key];
  });
  return {
    player, paints, reports, commands,
    get video() { return video; },
    get worker() { return worker; },
    get caption() { return caption.textContent; },
    async play(id = "a", offset = 0) {
      player.start({id, path:id + ".webm"}, offset, "track", () => true);
      await Promise.resolve();
    },
    tick(time) { now = time; raf(); },
    post(message) { worker.onmessage({data:{epoch:1, ...message}}); },
  };
}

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
    assert.deepEqual(player.take(), {id:"a", status:"Playing", position:6, save:true});
    assert.equal(h.caption, String(6 * us));
    assert.deepEqual(h.paints, [0, 6]);
    player.pause();
    video.fire("pause");
    player.seek(3);
    video.fire("seeked");
    assert.deepEqual(player.take(), {id:"a", status:"Paused", position:3, save:true});
    assert.equal(h.caption, String(3 * us));
  });
}

test("restoring an offset retires the initial observer and stop retires its movie", async t => {
  const h = setup(t, "browser");
  await h.play("a", 4);
  const {video, player} = h;
  const late = video.deliver;
  video.fire("loadedmetadata");
  late(0);
  assert.equal(player.state.opening, true);
  video.fire("seeked");
  assert.equal(player.take().position, 4);
  const stale = video.deliver;
  player.stop();
  await h.play("b");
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

test("cancelling a pending audio resume closes the decoder before any open", async t => {
  const gate = Promise.withResolvers();
  let closes = 0;
  const h = setup(t, "static", {
    state:"suspended", currentTime:0, createAnalyser:() => ({connect() {}, disconnect() {}}),
    resume:() => gate.promise, async close() { closes++; },
  });
  await h.play();
  assert.equal(h.player.state.opening, true);
  h.player.revoke();
  gate.resolve();
  await gate.promise;
  await Promise.resolve();
  assert.equal(closes, 1);
  assert.deepEqual(h.commands.map(command => command.type), ["close"]);
  assert.equal(h.player.active, false);
  assert.match(h.player.take().status, /revoked/);
});

test("a delayed audio resume cannot restart pulls from the paused epoch", async t => {
  const gate = Promise.withResolvers();
  const device = {
    state:"running", currentTime:0, createAnalyser:() => ({connect() {}, disconnect() {}}),
    resume:() => gate.promise, async close() {},
  };
  const h = setup(t, "static", device);
  await h.play();
  h.post({type:"ready", duration:8 * us, audio:false});
  h.post({type:"batch", packets:[picture(0, 9)]});
  h.tick(0);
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
  assert.equal(h.player.state.playing, true);
  assert.deepEqual(h.paints, [9, 7]);
});
