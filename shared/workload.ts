// Spec: docs/specs/scene-and-host.md, docs/specs/devtools-and-ci-runbook.md (CON-SCENE-MUTATION, CON-BENCHMARK-MATRIX, CTR-HOST-CONTRACT-0.1, CTR-GCP-0.1)
import {
  assertScene,
  assertEventClicks,
  assertReorder,
  dispatchEvent,
  flush,
  snapshot,
} from "./scene.js";

type Settle = () => Promise<void> | void;
type DriveOp = "counter" | "window" | "theme" | "reorder" | "collapse";
type Drive = (op: DriveOp, value?: unknown) => void;

interface Measurement {
  iterations: number;
  ms: number;
  mutations: number;
}

declare global {
  var __cavettoInteractiveClick: ((expectedCount?: number) => Promise<void>) | undefined;
  var __cavettoInteractiveDynamic: ((op: string, value: unknown) => Promise<void>) | undefined;
  var __cavettoMatchedInit: (() => Promise<void>) | undefined;
  var __cavettoMatchedStep: ((stepIndex: unknown) => Promise<void>) | undefined;
  var __cavettoExpectedClicks: number | undefined;
}

function requireDrive(): Drive {
  const drive = globalThis.__cavettoDrive;
  if (typeof drive !== "function") throw Error("Component not mounted");
  return drive as Drive;
}

export async function runBenchmark(framework: string, settle: Settle) {
  const drive = requireDrive();
  await settle();
  assertScene(0, 0, "light");
  assertEventClicks(0);
  const initMutations = flush().length;
  const measurements: Record<string, Measurement> = {};
  let mutations = 0;
  async function measure(
    name: string,
    rounds: number,
    change: (iteration: number) => void,
  ) {
    const start = Date.now();
    for (let i = 1; i <= rounds; i++) { change(i); await settle(); }
    const ms = Date.now() - start;
    const batch = flush();
    measurements[name] = { iterations: rounds, ms, mutations: batch.length };
    mutations += batch.length;
  }
  await measure("counter", 256, (i) => drive("counter", i));
  await measure("window", 40, (i) => drive("window", i));
  await measure("theme", 50, (i) => drive("theme", i % 2 ? "dark" : "light"));
  await measure("event_roundtrip", 1000, () => { dispatchEvent("event-button"); });
  assertEventClicks(1000);
  await measure("keyed_reorder", 20, () => drive("reorder"));
  assertReorder();
  drive("collapse");
  await settle();
  mutations += flush().length;
  const final = assertScene(256, 40, "light");
  assertEventClicks(1000);
  const result = { framework, initMutations, mutations, measurements, final, scene: snapshot() };
  console.log("BENCH_RESULT:" + JSON.stringify(result));
  console.log("CAVETTO_SCENE_OK:" + framework);
  // A second HBC invocation in the SAME persistent Hermes runtime performs
  // a real registered framework event and emits actual update mutations.
  globalThis.__cavettoInteractiveClick = async function(expectedCount = 1001) {
    dispatchEvent("event-button");
    await settle();
    assertEventClicks(expectedCount);
    const batch = flush();
    if (!batch.some((op) => Array.isArray(op) && op[0] === "text")) throw Error("click produced no text mutation");
    console.log("HERMES_INTERACTIVE_RESULT:" + framework + ":" + expectedCount + ":" + batch.length);
  };
  globalThis.__cavettoInteractiveDynamic = async function(op: string, value: unknown) {
    drive(op as DriveOp, value);
    await settle();
    const batch = flush();
    console.log("HERMES_DYNAMIC_RESULT:" + framework + ":" + op + ":" + batch.length);
  };
  globalThis.__cavettoMatchedInit = async function() {
    drive("theme", "light");
    drive("counter", 256);
    await settle();
    flush();
  };
  globalThis.__cavettoMatchedStep = async function(stepIndex: unknown) {
    const idx = Number(stepIndex) || 1;
    drive("theme", idx % 2 === 1 ? "dark" : "light");
    drive("counter", 256 + (idx % 2));
    globalThis.__cavettoExpectedClicks = (globalThis.__cavettoExpectedClicks || 1000) + 1;
    dispatchEvent("event-button");
    await settle();
    const batch = flush();
    if (batch.length !== 3) throw Error("matched step expected 3 ops, got " + batch.length);
  };
}
