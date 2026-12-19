#!/usr/bin/env node
/**
 * L4/L5/L6 Unified Cross-Platform TypeScript Runtime & Benchmark Suite.
 *
 * Drives a live Runtime Host `--endpoint` (Linux Xvfb, macOS, Windows,
 * Web Chrome bridge, iOS Simulator, Android KVM AVD) over `/runtime/v1/rpc`:
 * - DB5 storage capability verification & T4=null enforcement
 * - Interactive framework Settings flow + 79-component UIKit showcase
 * - Inspector redaction, capability probes, hot reload (gen-2)
 * - 20x independent Scenario IR replay + latency percentiles
 * - Matched host action/workload performance benchmark (`bench.run_matched` or timed `host.input`)
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import {
  CavettoTestSdkClient,
  computeLatencyStats,
  type ScenarioSpec,
} from "../../packages/cavetto-test-sdk/src/index.ts";

function getArg(argv: string[], flag: string, fallback: string | null = null): string | null {
  const idx = argv.indexOf(flag);
  if (idx >= 0 && idx + 1 < argv.length) return argv[idx + 1] ?? fallback;
  return fallback;
}

function hasFlag(argv: string[], flag: string): boolean {
  return argv.includes(flag);
}

async function main() {
  const argv = process.argv.slice(2);
  const endpoint = getArg(argv, "--endpoint");
  if (!endpoint) {
    throw new Error("Usage: run-ts.mjs tests/ts/run-runtime-suite.ts --endpoint <url> --framework <solid|uikit> [options]");
  }
  const principal = getArg(argv, "--principal");
  if (argv.includes("--principal") && (!principal || principal.startsWith("--"))) {
    throw new Error("Missing --principal value");
  }
  const token = getArg(argv, "--token");
  if (argv.includes("--token") && (!token || token.startsWith("--"))) {
    throw new Error("Missing --token value. Prefer CAVETTO_DEV_RUNTIME_TOKEN");
  }
  const framework = getArg(argv, "--framework", "solid")!;
  const mode = getArg(argv, "--mode", "full")!;
  const platformName = getArg(argv, "--platform", process.platform)!;
  const archName = getArg(argv, "--arch", process.arch)!;

  const benchSteps = Number(getArg(argv, "--steps", "20"));
  const replayCount = Number(getArg(argv, "--replays", "20"));
  const outPath = getArg(argv, "--out");
  const smokeJsonRaw = getArg(argv, "--smoke-json");
  const smokeInfo = smokeJsonRaw ? JSON.parse(smokeJsonRaw) : null;
  const requireCapture = hasFlag(argv, "--require-capture");
  const expectScopeDebug = hasFlag(argv, "--expect-scope-debug");

  
interface StatusData {
  target?: { backend?: string; execution_mode?: string; session_id?: string; generation_id?: string };
  storeHealth?: { db5_capability?: { backend?: string } };
  telemetry?: { first_frame_ms?: number | null; process_rss_kib?: number | null; t4_gpu_present_latency_ms?: null; [key: string]: unknown } | null;
  session?: { generation_id?: string };
}
interface ObserveData { nodeCount?: number }
interface RenderStatsData { compositor_layers_drawn?: number; blur_passes_executed?: number; last_resolved_blur_algorithm?: string }
interface InspectModule { module_id?: string; root_handle_id?: string }
interface TraceData { events?: unknown[] }

  const sdk = new CavettoTestSdkClient({
    endpoint,
    ...(token === null ? {} : { token }),
    principalId: principal ?? `ts-suite-${platformName}-${framework}`,
  });

  const statusRes = await sdk.status();
  assert.equal(statusRes.ok, true, `session.status failed: ${JSON.stringify(statusRes)}`);
  const statusData = (statusRes.data ?? {}) as StatusData;
  const backendName = statusData.target?.backend;
  const executionMode = statusData.target?.execution_mode;
  assert.equal(backendName, "rune", "unexpected or missing UI backend");
  assert.ok(executionMode && ["native-window", "native-headless", "web-wasi-worker"].includes(executionMode),
    "unexpected or missing execution mode");
  if (hasFlag(argv, "--backend")) assert.equal(backendName, getArg(argv, "--backend"));
  if (hasFlag(argv, "--execution-mode")) assert.equal(executionMode, getArg(argv, "--execution-mode"));
  const verifyClick = async (result: Awaited<ReturnType<typeof sdk.actTimed>>, targetId: string) => {
    assert.ok(result.response.data);
    const dispatch = await sdk.traceHostInput(result.response.data);
    assert.equal(dispatch.backend, backendName);
    assert.equal(dispatch.sessionId, statusData.target?.session_id);
    assert.equal(dispatch.generationId, statusData.target?.generation_id);
    assert.equal(dispatch.targetId, targetId);
    assert.equal(dispatch.inputKind, "click");
  };
  const db5 = statusData.storeHealth?.db5_capability;
  assert.ok(db5 && typeof db5.backend === "string", `missing DB5 capability in status: ${JSON.stringify(statusRes.data)}`);

  const initialTelemetry = statusData.telemetry ?? null;
  if (initialTelemetry && "t4_gpu_present_latency_ms" in initialTelemetry) {
    assert.equal(initialTelemetry.t4_gpu_present_latency_ms, null, "T4 metric must remain strictly null");
  }

  const leaseEpoch = await sdk.acquireController(600);
  assert.ok(leaseEpoch >= 1, `expected valid controller lease_epoch, got ${leaseEpoch}`);

  const initialObs = await sdk.observe();
  assert.equal(initialObs.ok, true, `ui.observe failed: ${JSON.stringify(initialObs)}`);
  assert.ok((((initialObs.data ?? {}) as ObserveData).nodeCount ?? 0) >= 5, `expected live scene nodeCount >= 5`);

  const actionRttsUs: number[] = [];
  let benchReport: unknown = null;
  let replaySummary: unknown = null;
  let postReloadGeneration: string | null = null;
  let captureOk = false;

  if (mode === "bench") {
    const matchedRes = await sdk.runMatchedBenchmark(benchSteps);
    assert.equal(matchedRes.ok, true, `bench.run_matched failed: ${JSON.stringify(matchedRes)}`);
    assert.ok(matchedRes.data, "missing bench.run_matched payload");
    assert.equal(matchedRes.data.t4_gpu_present_latency_ms, null, "T4 must remain null");
    assert.equal(matchedRes.data.dropped_or_overwritten, 0, "coalescing/bench dropped frames > 0");
    benchReport = matchedRes.data;
  } else if (framework === "uikit") {
    const tTab = await sdk.actTimed("tab-overlays-btn", "click");
    assert.equal(tTab.response.ok, true, `uikit tab-overlays-btn click failed`);
    await verifyClick(tTab, "tab-overlays-btn");
    actionRttsUs.push(tTab.rttUs);
    await sdk.waitForId("showcase-overlays-panel", 8000);

    const tOpen = await sdk.actTimed("showcase-open-dialog-btn", "click");
    assert.equal(tOpen.response.ok, true, `uikit showcase-open-dialog-btn click failed`);
    actionRttsUs.push(tOpen.rttUs);
    await sdk.waitForId("showcase-dialog", 8000);

    const tClose = await sdk.actTimed("showcase-close-dialog-btn", "click");
    assert.equal(tClose.response.ok, true, `uikit showcase-close-dialog-btn click failed`);
    actionRttsUs.push(tClose.rttUs);

    // Exercise Compositor G2-G5 tab + render.set_blur_override + render.stats across all 6 hosts
    const tComp = await sdk.actTimed("tab-compositor-btn", "click");
    assert.equal(tComp.response.ok, true, `uikit tab-compositor-btn click failed`);
    actionRttsUs.push(tComp.rttUs);
    await sdk.waitForId("compositor-rotated-btn", 8000);

    const ovRes = await sdk.setRenderBlurOverride("dual_kawase");
    assert.equal(ovRes.ok, true, `render.set_blur_override(dual_kawase) failed: ${JSON.stringify(ovRes)}`);
    assert.equal((ovRes.data as { active_blur_override?: unknown } | undefined)?.active_blur_override, "dual_kawase");

    let statsData: RenderStatsData | null = null;
    const deadline = Date.now() + 10000;
    while (Date.now() < deadline) {
      const stRes = await sdk.renderStats();
      assert.equal(stRes.ok, true, `render.stats failed: ${JSON.stringify(stRes)}`);
      statsData = (stRes.data ?? null) as RenderStatsData | null;
      if (
        (statsData?.compositor_layers_drawn ?? 0) >= 1 &&
        (statsData?.blur_passes_executed ?? 0) >= 1 &&
        statsData?.last_resolved_blur_algorithm === "dual_kawase"
      ) {
        break;
      }
      await new Promise((r) => setTimeout(r, 50));
    }
    assert.ok(
      (statsData?.compositor_layers_drawn ?? 0) >= 1 &&
        (statsData?.blur_passes_executed ?? 0) >= 1 &&
        statsData?.last_resolved_blur_algorithm === "dual_kawase",
      `expected live compositor telemetry after dual_kawase override on ${platformName}, got ${JSON.stringify(statsData)}`
    );
    const resetRes = await sdk.setRenderBlurOverride("auto");
    assert.equal(resetRes.ok, true, `render.set_blur_override(auto) failed: ${JSON.stringify(resetRes)}`);

    // Switch back to the Base tab so showcase-btn-primary is mounted before interactive host benchmark
    const tBase = await sdk.actTimed("tab-base-btn", "click");
    assert.equal(tBase.response.ok, true, `uikit tab-base-btn click failed`);
    actionRttsUs.push(tBase.rttUs);
    await sdk.waitForId("showcase-btn-primary", 8000);

    // Run timed UIKit interactive benchmark if host supports bench.run_matched, else SDK actTimed loop
    const matchedTry = await sdk.runMatchedBenchmark(benchSteps);
    if (matchedTry.ok && matchedTry.data) {
      assert.equal(matchedTry.data.t4_gpu_present_latency_ms, null);
      benchReport = matchedTry.data;
    } else {
      const tabs = ["tab-base-btn", "tab-overlays-btn"];
      for (let i = 0; i < benchSteps; i++) {
        const tabId = tabs[i % tabs.length];
        assert.ok(tabId, `missing benchmark tab for step ${i}`);
        const res = await sdk.actTimed(tabId, "click");
        assert.equal(res.response.ok, true, `uikit benchmark step ${i} failed`);
        actionRttsUs.push(res.rttUs);
      }
      benchReport = {
        mode: "sdk_ui_act_fallback",
        framework: "uikit",
        steps: benchSteps,
        dropped_or_overwritten: 0,
        t4_gpu_present_latency_ms: null,
      };
    }
  } else {
    // 1. Inspector redaction check
    const insp = await sdk.inspectCatalog();
    assert.equal(insp.ok, true, `inspect.catalog failed`);
    const mods = ((insp.data ?? {}) as { modules?: InspectModule[] }).modules ?? [];
    const settingsMod = mods.find((m) => m.module_id === "settings");
    if (settingsMod?.root_handle_id) {
      const exp = await sdk.inspectExpand(settingsMod.root_handle_id);
      assert.equal(exp.ok, true, "inspect.expand(settings) failed");
      const entries = Object.fromEntries(((exp.data ?? {}) as { page?: { entries?: [string, { kind?: string }][] } }).page?.entries ?? []) as Record<string, { kind?: string }>;
      if (entries.apiKey) {
        assert.equal(entries.apiKey.kind, "redacted", `apiKey must stay redacted`);
      }
    }

    // 2. Settings Save -> Fault -> Retry -> Toast + Theme Toggle + Dialog/Race
    const saveBtnId = framework === "redux" ? "save-btn" : "save-settings-btn";
    const a1 = await sdk.actTimed(saveBtnId, "click");
    assert.equal(a1.response.ok, true, `${saveBtnId} click failed: ${JSON.stringify(a1.response)}`);
    await verifyClick(a1, saveBtnId);
    actionRttsUs.push(a1.rttUs);
    await sdk.waitForId("retry-save-btn", 8000);

    const a2 = await sdk.actTimed("retry-save-btn", "click");
    assert.equal(a2.response.ok, true, `retry-save-btn click failed: ${JSON.stringify(a2.response)}`);
    actionRttsUs.push(a2.rttUs);
    await sdk.waitForId("saved-toast", 8000);

    const a3 = await sdk.actTimed("theme-toggle-btn", "click");
    assert.equal(a3.response.ok, true, `theme-toggle-btn click failed: ${JSON.stringify(a3.response)}`);
    actionRttsUs.push(a3.rttUs);

    if (framework === "redux") {
      const aRace = await sdk.actTimed("trigger-race-btn", "click");
      assert.equal(aRace.response.ok, true, "trigger-race-btn click failed");
      actionRttsUs.push(aRace.rttUs);
    } else {
      const a4 = await sdk.actTimed("open-dialog-btn", "click");
      assert.equal(a4.response.ok, true, "open-dialog-btn click failed");
      actionRttsUs.push(a4.rttUs);
      await sdk.waitForId("confirm-dialog", 8000);
    }

    // 3. Capability registry + honest unsupported camera check
    const caps = await sdk.capList();
    assert.equal(caps.ok, true, "capability.list failed");
    assert.ok(
      (((caps.data ?? {}) as { capabilities?: { descriptor?: { id?: string } }[] }).capabilities ?? []).some((c) => c.descriptor?.id === "media.camera"),
      "media.camera descriptor missing"
    );
    const camProbe = await sdk.capInvoke("media.camera", "probe");
    assert.equal(camProbe.ok, false, "media.camera must deny or report unsupported");

    // 4. Optional live SpiderMonkey debugger verification
    if (expectScopeDebug) {
      const tgts = await sdk.call<{ targets?: { scope_debug_supported?: boolean }[] }>("debug.targets.list", {});
      assert.equal(tgts.ok, true);
      assert.equal(tgts.data?.targets?.[0]?.scope_debug_supported, true);
    }

    // 5. Hot reload -> advances generation monotonically while keeping controller lease
    const initialGenStr = String(statusData.session?.generation_id ?? "gen-1");
    const initialGenNum = Number.parseInt(initialGenStr.replace(/^gen-/, ""), 10) || 1;
    const expectedNextGen = `gen-${initialGenNum + 1}`;
    const rel = await sdk.reloadApp();
    assert.equal(rel.ok, true, `reloadApp failed: ${JSON.stringify(rel)}`);
    const relData = (rel.data ?? {}) as { new_generation?: string };
    assert.equal(relData.new_generation, expectedNextGen, `expected ${expectedNextGen}, got ${relData.new_generation}`);
    postReloadGeneration = relData.new_generation ?? null;

    // 6. Matched host benchmark (live SpiderMonkey, or SDK timed host.input on Web)
    const matchedRes = await sdk.runMatchedBenchmark(benchSteps);
    if (matchedRes.ok && matchedRes.data) {
      assert.equal(matchedRes.data.t4_gpu_present_latency_ms, null, "T4 must remain null");
      benchReport = matchedRes.data;
    } else {
      for (let i = 0; i < benchSteps; i++) {
        const res = await sdk.actTimed("theme-toggle-btn", "click");
        assert.equal(res.response.ok, true, `sdk timed action ${i} failed`);
        actionRttsUs.push(res.rttUs);
      }
      benchReport = {
        mode: "sdk_host_input_fallback",
        framework,
        steps: benchSteps,
        dropped_or_overwritten: 0,
        t4_gpu_present_latency_ms: null,
      };
    }

    // 7. 20x independent Scenario IR replay
    const scenario: ScenarioSpec = {
      scenario_id: `ts-standard-20x-${framework}`,
      scenario_version: "0.1.0",
      description: `Standard 20x replay verification for ${framework}`,
      lifecycle_policy: "reset_fixture",
      steps: [
        { action: "click", target_id: saveBtnId },
        { action: "click", target_id: "retry-save-btn" },
      ],
      assertions: [
        {
          assertion_id: "toast-exists",
          target_id: "saved-toast",
          kind: "element_exists",
          expected: true,
        },
      ],
    };

    if (replayCount > 0) {
      const replayTimesUs: number[] = [];
      const replayStart = process.hrtime.bigint();
      for (let i = 0; i < replayCount; i++) {
        const rReload = await sdk.reloadApp();
        assert.equal(rReload.ok, true, `reloadApp before replay ${i} failed`);
        const t0 = process.hrtime.bigint();
        const r = await sdk.runScenario(scenario);
        const dtUs = Number((process.hrtime.bigint() - t0) / 1000n);
        assert.equal(r.ok, true, `replay ${i} failed: ${JSON.stringify(r)}`);
        assert.equal((r.data as { outcome?: unknown } | undefined)?.outcome, "passed", `replay ${i} outcome != passed: ${JSON.stringify(r.data)}`);
        replayTimesUs.push(dtUs);
      }
      const replayTotalMs = Math.round((Number((process.hrtime.bigint() - replayStart) / 1000n) / 1000) * 100) / 100;
      const tr = await sdk.trace();
      assert.equal(tr.ok, true);
      const traceData = (tr.data ?? {}) as TraceData;
      assert.ok((traceData.events?.length ?? 0) >= replayCount, "expected trace events >= replays");
      replaySummary = {
        replays: replayCount,
        total_ms: replayTotalMs,
        events_recorded: traceData.events?.length ?? 0,
        latency_us: computeLatencyStats(replayTimesUs),
      };
    }
  }

  // Optional native frame capture check
  if (mode !== "bench") {
    const capRes = await sdk.capture();
    captureOk = Boolean(capRes.ok);
    if (requireCapture) {
      assert.equal(captureOk, true, `Native ui.capture_frame failed: ${JSON.stringify(capRes)}`);
    }
  }

  const finalStatus = await sdk.status();
  assert.equal(finalStatus.ok, true, "runtime status unavailable after suite");
  const finalData = (finalStatus.data ?? {}) as StatusData;
  assert.equal(finalData.target?.backend, backendName);
  assert.equal(finalData.target?.execution_mode, executionMode);
  assert.equal(finalData.target?.session_id, statusData.target?.session_id);
  const finalTelemetry = finalData.telemetry ?? initialTelemetry;
  if (finalTelemetry && "t4_gpu_present_latency_ms" in finalTelemetry) {
    assert.equal(finalTelemetry.t4_gpu_present_latency_ms, null, "T4 must remain null");
  }

  const summary = {
    schema: "cavetto-standard-suite/v2",
    commit_sha: process.env.GITHUB_SHA,
    ci_run_id: process.env.GITHUB_RUN_ID,
    mode,
    platform: platformName,
    arch: archName,
    backend: backendName,
    execution_mode: executionMode,
    framework,
    db5_backend: db5.backend,
    lease_epoch: leaseEpoch,
    post_reload_generation: postReloadGeneration,
    frame_capture_ok: captureOk,
    os_smoke: smokeInfo,
    first_frame_ms: finalTelemetry?.first_frame_ms ?? null,
    process_rss_kib: finalTelemetry?.process_rss_kib ?? null,
    sdk_action_rtt_us: computeLatencyStats(actionRttsUs),
    host_benchmark: benchReport,
    scenario_replay: replaySummary,
    t4_gpu_present_latency_ms: null,
  };

  if (outPath) {
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, JSON.stringify(summary, null, 2) + "\n");
  }
  console.log("TS_RUNTIME_SUITE_PASS:" + JSON.stringify(summary));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
