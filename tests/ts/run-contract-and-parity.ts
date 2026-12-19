#!/usr/bin/env node
/**
 * L3 Unified TypeScript Suite:
 * 1. Verifies 81-component UI Kit export & Settings/Redux scene contract parity.
 * 2. Verifies reactive benchmark workload (`dist/solid.debug.js`) semantic tree & timing gates.
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { computeLatencyStats } from "../../packages/cavetto-test-sdk/src/index.ts";

function parseArgs(argv: string[]) {
  const outIdx = argv.indexOf("--out");
  return {
    outPath: outIdx >= 0 ? argv[outIdx + 1] : null,
  };
}

interface SceneNode {
  type: string;
  name?: string | undefined;
  attrs?: Record<string, unknown> | undefined;
  text?: string | undefined;
  children?: SceneNode[] | undefined;
}

function normalizeScene(node: SceneNode | null | undefined): SceneNode | null {
  if (!node) return null;
  if (node.type === "comment") return null;
  if (node.type === "text") return { type: "text", text: String(node.text ?? "") };
  const outChildren: SceneNode[] = [];
  for (const child of node.children || []) {
    const norm = normalizeScene(child);
    if (!norm) continue;
    if (norm.type === "text") {
      const prev = outChildren[outChildren.length - 1];
      if (prev && prev.type === "text") {
        prev.text = `${prev.text ?? ""}${norm.text ?? ""}`;
      } else if ((norm.text ?? "").trim().length > 0) {
        outChildren.push({ type: "text", text: norm.text });
      }
    } else {
      outChildren.push(norm);
    }
  }
  return {
    type: node.type,
    name: node.name,
    attrs: node.attrs,
    children: outChildren,
  };
}

type EmitOp = unknown[];
type DemoCtx = Record<string, unknown> & {
  __cavettoTick?: () => Promise<void>;
  __cavettoDispatchEvent?: (payload: { publicId: string; eventType: string }) => void;
};
type ReactiveCtx = Record<string, unknown> & {
  __cavettoMatchedInit?: () => Promise<void>;
  __cavettoMatchedStep?: (step: number) => Promise<void>;
};

async function runDemoConformance(bundlePath: string, label: string) {
  const code = fs.readFileSync(bundlePath, "utf8");
  let opsLog: EmitOp[] = [];
  const state: { inspectorSnapshot: { apiKey?: unknown } | null } = { inspectorSnapshot: null };
  const ctx: DemoCtx = {
    console,
    setTimeout,
    clearTimeout,
    queueMicrotask,
    Promise,
    performance,
    TextEncoder,
    Uint8Array,
    ArrayBuffer,
    process: { env: { NODE_ENV: "development" } },
    cavettoEmit: (jsonStr: string) => {
      opsLog.push(...(JSON.parse(jsonStr) as EmitOp[]));
    },
    __cavettoInspectorPublish: (_mod: string, val: unknown) => {
      state.inspectorSnapshot = val as { apiKey?: unknown } | null;
    },
    __cavettoCapabilityCall: (capId: string) => ({
      status: capId === "hardware.camera" ? "unsupported" : "invoked",
    }),
  };
  ctx.globalThis = ctx;
  ctx.self = ctx;
  vm.createContext(ctx);
  vm.runInContext(code, ctx, { filename: bundlePath });

  const settle = async () => {
    await new Promise((r) => setTimeout(r, 10));
    await ctx.__cavettoTick?.();
  };
  await settle();

  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "settings-app"), `${label}: settings-app mounted`);
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "save-settings-btn"), `${label}: save button mounted`);

  const t0 = process.hrtime.bigint();
  opsLog = [];
  ctx.__cavettoDispatchEvent?.({ publicId: "save-settings-btn", eventType: "click" });
  await settle();
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "retry-save-btn"), `${label}: retry button mounted`);

  opsLog = [];
  ctx.__cavettoDispatchEvent?.({ publicId: "retry-save-btn", eventType: "click" });
  await settle();
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "saved-toast"), `${label}: toast mounted`);

  opsLog = [];
  ctx.__cavettoDispatchEvent?.({ publicId: "theme-toggle-btn", eventType: "click" });
  await settle();
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "theme" && op[3] === "light"), `${label}: light theme applied`);

  opsLog = [];
  ctx.__cavettoDispatchEvent?.({ publicId: "open-dialog-btn", eventType: "click" });
  await settle();
  assert.ok(opsLog.some((op) => op[0] === "attr" && op[2] === "id" && op[3] === "confirm-dialog"), `${label}: dialog mounted`);
  const flowMs = Number((process.hrtime.bigint() - t0) / 1000n) / 1000;

  if (label === "solid") {
    assert.ok(state.inspectorSnapshot?.apiKey, "inspector state snapshot populated");
  }
  return { framework: label, flow_ms: Math.round(flowMs * 100) / 100 };
}

async function runReactiveBundle(bundlePath: string, fw: string) {
  const code = fs.readFileSync(bundlePath, "utf8");
  const batches: EmitOp[][] = [];
  const logs: string[] = [];
  const ctx: ReactiveCtx = {
    console: { log: (m: unknown) => logs.push(String(m)), warn: () => {}, error: () => {} },
    queueMicrotask: (cb: () => void) => Promise.resolve().then(cb),
    setTimeout: (cb: () => void) => {
      cb();
      return 0;
    },
    clearTimeout: () => {},
    requestAnimationFrame: (cb: (ts: number) => void) => {
      cb(Date.now());
      return 0;
    },
    cancelAnimationFrame: () => {},
    TextEncoder,
    Uint8Array,
    ArrayBuffer,
    cavettoEmit: (raw: string) => batches.push(JSON.parse(raw) as EmitOp[]),
  };
  ctx.globalThis = ctx;
  ctx.self = ctx;
  vm.createContext(ctx);

  const evalStart = process.hrtime.bigint();
  vm.runInContext(code, ctx, { filename: bundlePath });
  await new Promise((r) => setImmediate(r));
  const evalTotalMs = Number((process.hrtime.bigint() - evalStart) / 1000n) / 1000;

  const benchLine = logs.find((l) => l.startsWith("BENCH_RESULT:"));
  assert.ok(benchLine, `${bundlePath} missing BENCH_RESULT`);
  const bench = JSON.parse(benchLine.slice("BENCH_RESULT:".length));
  assert.deepEqual(bench.final, { count: 256, start: 40, theme: "light", renderedRows: 48 }, `${fw} wrong final state`);

  const matchedUs: number[] = [];
  await ctx.__cavettoMatchedInit?.();
  for (let s = 1; s <= 12; s++) {
    const beforeLen = batches.length;
    const t0 = process.hrtime.bigint();
    await ctx.__cavettoMatchedStep?.(s);
    const stepUs = Number((process.hrtime.bigint() - t0) / 1000n);
    matchedUs.push(stepUs);
    const emitted = batches.slice(beforeLen);
    assert.equal(emitted.length, 1, `${fw} step ${s} expected 1 batch`);
    const firstBatch = emitted[0];
    assert.ok(firstBatch, `${fw} step ${s} missing batch`);
    assert.equal(firstBatch.length, 3, `${fw} step ${s} expected 3 ops`);
    const types = firstBatch.map((op) => op[0]).sort().join(",");
    assert.equal(types, "attr,text,text", `${fw} step ${s} op types mismatch: ${types}`);
  }

  return {
    framework: fw,
    mutations: bench.mutations,
    initMutations: bench.initMutations,
    measurements: bench.measurements,
    node_workload_ms: Math.round(evalTotalMs * 100) / 100,
    matched_step_latency: computeLatencyStats(matchedUs),
    normalizedScene: normalizeScene(bench.scene),
  };
}

/** Drive the same compiled buttons used by the Foundation hosts. */
async function verifyFoundationControls() {
  for (const app of ["images", "video"]) {
    const file = path.join("dist", `${app}.debug.js`);
    const ctx: DemoCtx & { __cavettoReceive?: (payload: unknown) => string } = {
      console, setTimeout, clearTimeout, queueMicrotask, cavettoEmit: () => undefined,
    };
    vm.runInNewContext(fs.readFileSync(file, "utf8"), ctx, { filename: file });
    const receive = ctx.__cavettoReceive;
    assert.ok(receive && ctx.__cavettoDispatchEvent && ctx.__cavettoTick);
    async function load(value: unknown) {
      receive?.({ type: "state", value });
      await ctx.__cavettoTick?.();
    }
    async function click(publicId: string, expected: unknown) {
      ctx.__cavettoDispatchEvent?.({ publicId, eventType: "click" });
      await ctx.__cavettoTick?.();
      assert.deepEqual(JSON.parse(ctx.__cavettoReceive?.({ type: "drain" }) ?? ""), expected, publicId);
    }
    if (app === "images") {
      const image = { id: "i", name: "Image", edits: { brightness: 0 }, hidden: false, labels: "" };
      await load({ items: [image] });
      const edit = (value: string) => ({ action: "images_edit", id: image.id, edit: value });
      await click("image-brighter", edit("brightness_up"));
      await click("image-darker", edit("brightness_down"));
      await click("image-hidden", edit("hidden"));
      await load({ items: [{ ...image, hidden: true }] });
      await click("image-hidden-library", null);
      await click("image-hidden", edit("hidden"));
    } else {
      await load({ playlist: [{ id: "a", title: "A" }, { id: "b", title: "B" }], current: "a", position: 0 });
      await click("video-playlist-next", { action: "video_next" });
      await click("video-playlist-previous", { action: "video_previous" });
      await click("video-next", null);
      await click("video-select", { action: "video_select", id: "b" });
    }
  }
}


async function main() {
  await verifyFoundationControls();
  const { outPath } = parseArgs(process.argv.slice(2));
  const registry = JSON.parse(fs.readFileSync("packages/ui-kit/registry.json", "utf8"));
  assert.equal(registry.components.length, 81, "registry must track all 81 components");

  const exportChecks: Array<[string, ...string[]]> = [
    ["solid", "packages/ui-kit/solid/base.jsx", "packages/ui-kit/solid/inputs.jsx", "packages/ui-kit/solid/overlays.jsx", "packages/ui-kit/solid/collections.jsx", "packages/ui-kit/solid/data_content.jsx", "packages/ui-kit/solid/companions.jsx", "packages/ui-kit/solid/motion.jsx"],
  ];

  const readExportSurface = (filePath: string, seen: Set<string> = new Set()): string => {
    const abs = path.resolve(filePath);
    if (seen.has(abs)) return "";
    seen.add(abs);
    const source = fs.readFileSync(abs, "utf8");
    let surface = source;
    for (const match of source.matchAll(/export\s+\*\s+from\s+["']([^"']+)["']\s*;?/g)) {
      if (!match[1]) continue;
      const target = path.resolve(path.dirname(abs), match[1]);
      if (fs.existsSync(target)) surface += "\n" + readExportSurface(target, seen);
    }
    return surface;
  };

  for (const [fw, ...files] of exportChecks) {
    const combined = files.map((f) => readExportSurface(f)).join("\n");
    for (const comp of registry.components) {
      const exported = new RegExp(`export\\s+(?:function|const|class|let|var)\\s+${comp.name}\\b|export\\s*\\{[^}]*\\b(?:as\\s+)?${comp.name}\\b[^}]*\\}`);
      assert.ok(exported.test(combined), `${fw} UI Kit missing export '${comp.name}'`);
    }
  }

  const demoResults: Record<string, unknown> = {};
  for (const fw of ["solid"]) {
    const debugBundle = path.join("dist", `settings-${fw}.debug.js`);
    assert.ok(fs.existsSync(debugBundle), `Missing bundle ${debugBundle} (run node tools/build.mjs --all --profile=debug)`);
    demoResults[fw] = await runDemoConformance(debugBundle, fw);
  }

  const reactiveResults: Record<string, unknown> = {};
  for (const fw of ["solid"]) {
    const benchBundle = path.join("dist", `${fw}.js`);
    assert.ok(fs.existsSync(benchBundle), `Missing bundle ${benchBundle} (run node tools/build.mjs)`);
    const res = await runReactiveBundle(benchBundle, fw);
    assert.ok(res.normalizedScene, `${fw} normalizedScene missing`);
    const { normalizedScene: _omitted, ...publicRes } = res;
    reactiveResults[fw] = publicRes;
  }

  const summary = {
    schema: "cavetto-ts-contract-parity/v1",
    uikit_components: registry.components.length,
    frameworks: ["solid"],
    demo_conformance: demoResults,
    reactive_workload: reactiveResults,
    t4_gpu_present_latency_ms: null,
  };

  if (outPath) {
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, JSON.stringify(summary, null, 2) + "\n");
  }
  console.log("TS_CONTRACT_AND_PARITY_PASS:" + JSON.stringify(summary));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
