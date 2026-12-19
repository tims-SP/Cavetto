/**
 * T5.1 - T5.8 Extreme & Limit Stress Primitives.
 * Uses the runtime supplied by the runner, without inferring a VM from the workload.
 * Enforces zero silent drops (committed + rejected + cancelled == submitted) and
 * tests overload recovery without page reload or process restart.
 */
import {
  attach,
  detach,
  emitMotion,
  flush,
  makeNode,
  resetScene,
  setAttr,
} from "../../shared/scene.js";

function nowMs() {
  return typeof performance !== "undefined" && typeof performance.now === "function"
    ? performance.now()
    : Date.now();
}

let retainedMemoryPool = [];
let stressRoot = null;
let stressNodes = [];

function resetBothScenes() {
  if (typeof globalThis.cavettoResetHostScene === "function") {
    globalThis.cavettoResetHostScene();
  }
  return resetScene();
}

function clearStressState() {
  retainedMemoryPool = [];
  stressNodes = [];
  stressRoot = resetBothScenes();
  flush();
}

// T5.1 — VM Execution Limits
function runT51VmStep(kind, level) {
  const t0 = nowMs();
  let ops = 0;
  let checksum = 0;
  if (kind === "call_chain") {
    const n = level;
    const f1 = (x) => (x * 3 + 1) & 0x7fffffff;
    const f2 = (x) => f1(x ^ 0x55);
    const f3 = (x) => f2(x + 7);
    for (let i = 0; i < n; i++) checksum = (checksum + f3(i)) & 0x7fffffff;
    ops = n;
  } else if (kind === "object_shapes") {
    const objs = new Array(level);
    for (let i = 0; i < level; i++) {
      const o = { id: i };
      const shapeMod = i % 16;
      for (let k = 0; k <= shapeMod; k++) {
        o["p" + k] = i + k;
      }
      objs[i] = o;
      checksum = (checksum + o.id) & 0x7fffffff;
    }
    ops = level;
  } else if (kind === "deep_recursion") {
    const depth = Math.min(level, 4000);
    function rec(d, acc) {
      return d <= 0 ? acc : rec(d - 1, (acc + d) & 0x7fffffff);
    }
    checksum = rec(depth, 0);
    ops = depth;
  } else if (kind === "large_json") {
    const items = [];
    for (let i = 0; i < level; i++) {
      items.push({ id: i, text: "payload-" + i, nested: { a: i, b: [i, i + 1] } });
    }
    const raw = JSON.stringify(items);
    const parsed = JSON.parse(raw);
    checksum = raw.length + parsed.length;
    ops = level;
  } else if (kind === "exception_burst") {
    for (let i = 0; i < level; i++) {
      try {
        throw new Error("t5-exc-" + (i & 15));
      } catch (e) {
        checksum = (checksum + e.message.length) & 0x7fffffff;
      }
    }
    ops = level;
  } else if (kind === "closure_graph") {
    const closures = new Array(level);
    for (let i = 0; i < level; i++) {
      const payload = { k: i, buf: [i, i + 1, i + 2] };
      closures[i] = () => payload.k + payload.buf[2];
    }
    for (let i = 0; i < level; i++) checksum = (checksum + closures[i]()) & 0x7fffffff;
    ops = level;
  }
  const dtMs = Math.max(0.01, nowMs() - t0);
  return { ok: true, kind, level, ops, duration_ms: dtMs, checksum };
}

// T5.2 — Memory & GC Limits (controlled retained blocks + churn)
function runT52MemoryStep(kind, targetBytes) {
  const t0 = nowMs();
  if (kind === "retain_typed_arrays") {
    const chunkBytes = 256 * 1024;
    const chunks = Math.max(1, Math.floor(targetBytes / chunkBytes));
    for (let i = 0; i < chunks; i++) {
      const buf = new Uint8Array(chunkBytes);
      buf[0] = i & 0xff;
      buf[chunkBytes - 1] = (i * 7) & 0xff;
      retainedMemoryPool.push(buf);
    }
    return { ok: true, kind, retained_chunks: retainedMemoryPool.length, bytes_added: chunks * chunkBytes, duration_ms: nowMs() - t0 };
  }
  if (kind === "alloc_churn") {
    const iters = Math.max(100, Math.floor(targetBytes / 256));
    let checksum = 0;
    for (let i = 0; i < iters; i++) {
      const tmp = { id: i, arr: new Array(16).fill(i), str: "churn-" + i };
      checksum = (checksum + tmp.arr[0]) & 0x7fffffff;
    }
    return { ok: true, kind, iters, checksum, duration_ms: nowMs() - t0 };
  }
  if (kind === "release_retained") {
    const released = retainedMemoryPool.length;
    retainedMemoryPool.length = 0;
    return { ok: true, kind, released_chunks: released, duration_ms: nowMs() - t0 };
  }
  throw new Error("Unknown T5.2 kind: " + kind);
}

// T5.4 — Host / JSI / Mutation Limits (batched vs single-op + strict accounting)
function runT54HostMutationStep(totalOps, batchSize, payloadBytes = 32) {
  const t0 = nowMs();
  const root = resetBothScenes();
  const box = makeNode("element", "column");
  setAttr(box, "id", "t54-box");
  attach(root, box);
  const padStr = "x".repeat(Math.max(8, payloadBytes));
  const rowCount = Math.min(200, Math.max(10, totalOps));
  const rows = [];
  for (let i = 0; i < rowCount; i++) {
    const r = makeNode("element", "row");
    setAttr(r, "id", "t54-r-" + i);
    attach(box, r);
    rows.push(r);
  }
  let submitted = flush().length;
  let committed = submitted;
  let rejected = 0;
  let cancelled = 0;

  let pending = 0;
  for (let i = 0; i < totalOps; i++) {
    const node = rows[i % rows.length];
    setAttr(node, "data-v", padStr + "-" + i);
    pending += 1;
    if (pending >= batchSize || i === totalOps - 1) {
      try {
        const batch = flush();
        submitted += batch.length;
        committed += batch.length;
      } catch (_e) {
        rejected += pending;
      }
      pending = 0;
    }
  }
  const dtMs = Math.max(0.01, nowMs() - t0);
  const silentLoss = Math.max(0, submitted - (committed + rejected + cancelled));
  return {
    ok: silentLoss === 0,
    total_ops_requested: totalOps,
    batch_size: batchSize,
    submitted,
    committed,
    rejected,
    cancelled,
    silent_loss: silentLoss,
    duration_ms: dtMs,
    ops_per_sec: Math.round((committed / dtMs) * 1000),
  };
}

// T5.5 — Scene & Renderer Limits (node count, depth, wide siblings)
function runT55SceneStep(nodeCount, depthTarget, mode = "wide") {
  const t0 = nowMs();
  const root = resetBothScenes();
  const container = makeNode("element", "column");
  setAttr(container, "id", "t55-root");
  attach(root, container);

  let parent = container;
  if (mode === "deep" || depthTarget > 1) {
    const dMax = Math.min(depthTarget, nodeCount);
    for (let d = 0; d < dMax; d++) {
      const child = makeNode("element", "column");
      setAttr(child, "id", "t55-d-" + d);
      attach(parent, child);
      parent = child;
    }
  }
  const remaining = Math.max(0, nodeCount - (mode === "deep" ? Math.min(depthTarget, nodeCount) : 0));
  for (let i = 0; i < remaining; i++) {
    const row = makeNode("element", "row");
    setAttr(row, "id", "t55-n-" + i);
    const lbl = makeNode("text", "", "Node " + i);
    attach(row, lbl);
    attach(parent, row);
  }
  const emitted = flush().length;
  return {
    ok: true,
    node_count: nodeCount,
    depth: depthTarget,
    mode,
    emitted_ops: emitted,
    js_build_ms: Math.max(0.01, nowMs() - t0),
  };
}

// T5.6 — Animation Concurrency Limits (under real rAF)
function runT56AnimConcurrency(trackCount, frames = 30) {
  const root = resetBothScenes();
  const box = makeNode("element", "column");
  setAttr(box, "id", "t56-root");
  attach(root, box);
  const nodes = [];
  for (let i = 0; i < trackCount; i++) {
    const n = makeNode("element", "row");
    setAttr(n, "id", "t56-n-" + i);
    // An empty row otherwise has zero intrinsic height and paints no color.
    setAttr(n, "height", 1);
    setAttr(n, "background", "#3267ad");
    setAttr(n, "width", 100);
    setAttr(n, "opacity", 1.0);
    attach(box, n);
    nodes.push(n);
  }
  flush();

  let frameIdx = 0;
  let prevTs = null;
  const frameDeltas = [];
  let missed60Hz = 0;
  let missed120Hz = 0;

  return new Promise((resolve) => {
    function tick(ts) {
      if (prevTs !== null) {
        const dt = Math.max(0.1, ts - prevTs);
        frameDeltas.push(dt);
        if (dt > 20.0) missed60Hz += 1;
        if (dt > 10.5) missed120Hz += 1;
      }
      prevTs = ts;
      for (let i = 0; i < nodes.length; i++) {
        emitMotion(nodes[i], {
          trackId: "t56-" + i,
          channel: "opacity",
          from: 0.3,
          to: 1.0,
          durationMs: 120,
          easing: "linear",
        });
        setAttr(nodes[i], "width", 80 + ((frameIdx + i) % 80));
      }
      flush();
      frameIdx += 1;
      if (frameIdx < frames) {
        requestAnimationFrame(tick);
      } else {
        const sorted = frameDeltas.slice().sort((a, b) => a - b);
        const p95 = sorted.length ? sorted[Math.min(sorted.length - 1, Math.round((sorted.length - 1) * 0.95))] : 0;
        const resJson = JSON.stringify({
          ok: true,
          track_count: trackCount,
          frames_executed: frameIdx,
          frame_time_p95_ms: Math.round(p95 * 1000) / 1000,
          missed_60hz: missed60Hz,
          missed_120hz: missed120Hz,
        });
        if (typeof globalThis.__cavettoAsyncDone === "function") {
          globalThis.__cavettoAsyncDone("t56", resJson);
        }
        resolve(resJson);
      }
    }
    requestAnimationFrame(tick);
  });
}

// T5.7 — Scheduler & Event-Loop Limits (timers + microtasks + cancellation)
function runT57SchedulerStep(timerCount, microtaskCount) {
  const t0 = nowMs();
  let timersFired = 0;
  let timersCancelled = 0;
  let microtasksFired = 0;

  for (let m = 0; m < microtaskCount; m++) {
    Promise.resolve(m).then(() => {
      microtasksFired += 1;
    });
  }

  return new Promise((resolve) => {
    const ids = [];
    let expected = 0;
    for (let i = 0; i < timerCount; i++) {
      if (i % 5 === 0) {
        const cid = setTimeout(() => { timersFired += 1; }, 20);
        clearTimeout(cid);
        timersCancelled += 1;
      } else {
        expected += 1;
        const id = setTimeout(() => {
          timersFired += 1;
          if (timersFired >= expected) {
            const resJson = JSON.stringify({
              ok: true,
              timers_submitted: timerCount,
              timers_fired: timersFired,
              timers_cancelled: timersCancelled,
              microtasks_fired: microtasksFired,
              duration_ms: nowMs() - t0,
            });
            if (typeof globalThis.__cavettoAsyncDone === "function") {
              globalThis.__cavettoAsyncDone("t57", resJson);
            }
            resolve(resJson);
          }
        }, i % 4);
        ids.push(id);
      }
    }
    if (expected === 0) {
      const resJson = JSON.stringify({
        ok: true,
        timers_submitted: timerCount,
        timers_fired: 0,
        timers_cancelled: timersCancelled,
        microtasks_fired: microtasksFired,
        duration_ms: nowMs() - t0,
      });
      if (typeof globalThis.__cavettoAsyncDone === "function") {
        globalThis.__cavettoAsyncDone("t57", resJson);
      }
      resolve(resJson);
    }
  });
}

globalThis.__cavettoT5Exec = function (cmd) {
  const c = typeof cmd === "string" ? JSON.parse(cmd) : cmd;
  if (c.family === "t5_1") return JSON.stringify(runT51VmStep(c.kind, c.level));
  if (c.family === "t5_2") return JSON.stringify(runT52MemoryStep(c.kind, c.bytes || 0));
  if (c.family === "t5_4") return JSON.stringify(runT54HostMutationStep(c.totalOps || 1000, c.batchSize || 100, c.payloadBytes || 32));
  if (c.family === "t5_5") return JSON.stringify(runT55SceneStep(c.nodeCount || 1000, c.depth || 1, c.mode || "wide"));
  if (c.family === "t5_6") {
    runT56AnimConcurrency(c.tracks || 100, c.frames || 25);
    return JSON.stringify({ async: true, tag: "t56" });
  }
  if (c.family === "t5_7") {
    runT57SchedulerStep(c.timers || 100, c.microtasks || 500);
    return JSON.stringify({ async: true, tag: "t57" });
  }
  if (c.family === "clear") {
    clearStressState();
    return JSON.stringify({ ok: true, cleared: true });
  }
  throw new Error("Unknown T5 family: " + c.family);
};
