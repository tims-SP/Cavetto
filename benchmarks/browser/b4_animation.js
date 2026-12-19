/**
 * B4 — Real `requestAnimationFrame` Animation & Interactive Workloads.
 * Uses real browser rAF scheduler (never fake timers) + `shared/scene.js` `emitMotion`.
 */
import {
  attach,
  detach,
  emitMotion,
  emitSharedTransition,
  flush,
  makeNode,
  resetScene,
  setAttr,
  setListener,
} from "../../shared/scene.js";

function nowMs() {
  return typeof performance !== "undefined" && typeof performance.now === "function"
    ? performance.now()
    : Date.now();
}

function summarizeMs(samples) {
  if (!samples.length) {
    return { samples: 0, min_ms: 0, p50_ms: 0, p90_ms: 0, p95_ms: 0, p99_ms: 0, max_ms: 0, mean_ms: 0 };
  }
  const s = samples.slice().sort((a, b) => a - b);
  const pct = (p) => s[Math.min(s.length - 1, Math.round((s.length - 1) * p))];
  const mean = s.reduce((a, b) => a + b, 0) / s.length;
  return {
    samples: s.length,
    min_ms: Math.round(s[0] * 1000) / 1000,
    p50_ms: Math.round(pct(0.5) * 1000) / 1000,
    p90_ms: Math.round(pct(0.9) * 1000) / 1000,
    p95_ms: Math.round(pct(0.95) * 1000) / 1000,
    p99_ms: Math.round(pct(0.99) * 1000) / 1000,
    max_ms: Math.round(s[s.length - 1] * 1000) / 1000,
    mean_ms: Math.round(mean * 1000) / 1000,
  };
}

let animRoot = null;
let animNodes = [];
let heroA = null;
let heroB = null;
let inputEventsHandled = 0;
let lastInputLatenciesMs = [];

function setupScene(nodeCount = 64) {
  const root = resetScene();
  animRoot = makeNode("element", "column");
  setAttr(animRoot, "id", "b4-anim-root");
  setAttr(animRoot, "width", "full");
  setAttr(animRoot, "height", "full");
  setAttr(animRoot, "padding", 12);
  setAttr(animRoot, "gap", 4);
  attach(root, animRoot);

  animNodes = [];
  for (let i = 0; i < nodeCount; i++) {
    const card = makeNode("element", "row");
    setAttr(card, "id", "anim-node-" + i);
    setAttr(card, "width", 120);
    setAttr(card, "height", 24);
    setAttr(card, "background", "#1f2937");
    setAttr(card, "opacity", 1.0);
    if (i === 0) {
      setListener(card, "click", (ev) => {
        inputEventsHandled += 1;
        if (typeof ev?.sentAtMs === "number") {
          lastInputLatenciesMs.push(Math.max(0, nowMs() - ev.sentAtMs));
        }
        setAttr(card, "background", inputEventsHandled % 2 ? "#2563eb" : "#1f2937");
      });
    }
    attach(animRoot, card);
    animNodes.push(card);
  }
  heroA = animNodes[0];
  heroB = animNodes[Math.max(1, nodeCount - 2)];
  if (heroA && heroB) {
    setAttr(heroA, "sharedId", "b4-shared");
    setAttr(heroB, "sharedId", "b4-shared");
  }
  flush();
}

globalThis.__cavettoB4Run = function (opts = {}) {
  const framesTarget = typeof opts.frames === "number" ? opts.frames : 90;
  const nodeCount = typeof opts.nodeCount === "number" ? opts.nodeCount : 64;
  setupScene(nodeCount);
  inputEventsHandled = 0;
  lastInputLatenciesMs = [];

  // Damped spring state for interruption & retargeting via cavetto-motion
  let springTarget = 200;
  const stiffness = 180;
  const damping = 18;

  const frameDeltasMs = [];
  const jsWorkMs = [];
  let missed60Hz = 0;
  let missed120Hz = 0;
  let prevTs = null;
  let frameIdx = 0;
  let totalBatches = 0;
  let cancelledCount = 0;

  return new Promise((resolve, reject) => {
    function step(ts) {
      try {
      const workT0 = nowMs();
      const dtMs = prevTs === null ? 16.67 : Math.max(0.1, ts - prevTs);
      if (prevTs !== null) {
        frameDeltasMs.push(dtMs);
        if (dtMs > 20.0) missed60Hz += 1;
        if (dtMs > 10.5) missed120Hz += 1;
      }
      prevTs = ts;

      // 1. Property & transform updates
      const phase = (frameIdx % 60) / 60.0;
      for (let i = 0; i < Math.min(24, animNodes.length); i++) {
        const w = 100 + Math.round(80 * Math.abs(Math.sin(phase * Math.PI + i * 0.2)));
        setAttr(animNodes[i], "width", w);
        setAttr(animNodes[i], "opacity", 0.5 + 0.5 * Math.cos(phase * Math.PI + i * 0.1));
      }

      // 2. Spring interruption & mid-flight retargeting (via cavetto-motion)
      if (animNodes[1] && (frameIdx === 0 || frameIdx === 20 || frameIdx === 45 || frameIdx === 70)) {
        const prevTarget = springTarget;
        if (frameIdx > 0) {
          springTarget = springTarget > 40 ? 40 : 220;
        }
        emitMotion(animNodes[1], {
          trackId: "spring-retarget",
          channel: "width",
          from: frameIdx === 0 ? 40 : prevTarget,
          to: springTarget,
          spring: { stiffness, damping, mass: 1.0 },
          interruption: "retarget_preserve_velocity",
        });
      }

      // 3. Timeline & Stagger tracks + Hero shared element transition
      if (frameIdx % 15 === 0) {
        for (let k = 2; k < Math.min(12, animNodes.length); k++) {
          emitMotion(animNodes[k], {
            trackId: "stagger-" + k,
            channel: "opacity",
            from: 0.4,
            to: 1.0,
            durationMs: 160 + k * 15,
            easing: "ease-out",
          });
        }
        if (heroA && heroB) {
          emitMotion(heroA, {
            trackId: "hero-shared",
            channel: "width",
            from: 120,
            to: 260,
            durationMs: 220,
            easing: "ease-in-out",
          });
          emitMotion(heroB, {
            trackId: "hero-shared-target",
            channel: "opacity",
            from: 0.5,
            to: 1.0,
            durationMs: 220,
            easing: "ease-in-out",
          });
        }
      }

      // The first committed frame supplies layout bounds. Reverse the live
      // shared session while its independent property tracks keep animating.
      if ((frameIdx === 15 || frameIdx === 30) && heroA && heroB) {
        const [from, to] = frameIdx === 15 ? [heroA, heroB] : [heroB, heroA];
        emitSharedTransition({
          sessionId: "b4-hero", sharedId: "b4-shared",
          sourceElementId: from.attrs.id, targetElementId: to.attrs.id,
          proxyKind: "live_proxy", spring: "smooth",
        });
      }

      // 4. Mid-flight cancellation & component destruction + large tree pressure
      const cancelFrame = Math.floor(framesTarget / 2);
      if (frameIdx === Math.max(1, cancelFrame - 3) && animNodes.length > 8) {
        const soonVictim = animNodes[animNodes.length - 1];
        emitMotion(soonVictim, {
          trackId: "cancelled-track",
          channel: "opacity",
          from: 1.0,
          to: 0.0,
          durationMs: 300,
          easing: "linear",
          actionOp: "start",
        });
      }
      if (frameIdx === cancelFrame && animNodes.length > 8) {
        const victim = animNodes.pop();
        if (victim === heroB) {
          heroB = null;
        }
        emitMotion(victim, {
          trackId: "cancelled-track",
          channel: "opacity",
          from: 1.0,
          to: 0.0,
          durationMs: 300,
          easing: "linear",
          actionOp: "cancel",
        });
        detach(victim);
        cancelledCount += 1;
      }

      totalBatches += flush().length;
      jsWorkMs.push(Math.max(0.01, nowMs() - workT0));
      frameIdx += 1;

      if (frameIdx < framesTarget) {
        requestAnimationFrame(step);
      } else {
        const resJson = JSON.stringify({
          proof: typeof globalThis.cavettoVmProof === "function"
            ? globalThis.cavettoVmProof()
            : { engine: "native-js" },
          frames_executed: frameIdx,
          total_mutation_ops: totalBatches,
          cancelled_midflight: cancelledCount,
          input_events_handled: inputEventsHandled,
          input_to_update_ms: summarizeMs(lastInputLatenciesMs),
          frame_delta_ms: summarizeMs(frameDeltasMs),
          js_work_ms: summarizeMs(jsWorkMs),
          missed_60hz_frames: missed60Hz,
          missed_120hz_frames: missed120Hz,
          t4_gpu_present_latency_ms: null
        });
        if (typeof globalThis.__cavettoAsyncDone === "function") {
          globalThis.__cavettoAsyncDone("b4", resJson);
        }
        resolve(resJson);
      }
      } catch (err) {
        const errJson = JSON.stringify({ error: String(err?.stack || err) });
        if (typeof globalThis.__cavettoAsyncDone === "function") {
          globalThis.__cavettoAsyncDone("b4", errJson);
        }
        reject(err);
      }
    }

    requestAnimationFrame(step);
  });
};
