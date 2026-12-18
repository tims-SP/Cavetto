// Spec: docs/specs/evidence-replay-and-testing.md, docs/specs/dev-runtime-control-plane.md (CON-TEST-CONTROL, CON-TEST-HOOKS-AND-ROUTES, CTR-TEST-RUN-0.1, CTR-DEBUG-FIRST-TEST-0.1)
/**
 * Unified TypeScript Test SDK client over the single Rust Development Runtime RPC protocol.
 * Supports both loopback HTTP and self-signed loopback HTTPS (`--tls`), layered latency
 * statistics (`p50/p95/p99/max/mean/stddev`), 20x Scenario replay, and `bench.run_matched`.
 */
import crypto from "node:crypto";
import http from "node:http";
import https from "node:https";

function describeError(err: unknown): string {
  if (typeof err === "object" && err !== null && "message" in err) {
    const message = (err as { message?: unknown }).message;
    if (message) return String(message);
  }
  return String(err);
}

export type LeaseRole = "observer" | "controller" | "owner";

export interface RuntimeResponse<T = unknown> {
  ok: boolean;
  summary?: string;
  data?: T;
  diagnostics?: unknown[];
  error?: { code?: string; message?: string; retryable?: boolean };
}

export interface ScenarioStep {
  action: "click" | "input" | "type" | "toggle" | "change" | "dismiss";
  target_id?: string;
  point?: [number, number];
  value?: unknown;
}

export interface ScenarioAssertion {
  assertion_id: string;
  target_id: string;
  kind: "element_exists" | "text_equals" | "dependency_calls_at_least";
  expected: unknown;
}

export interface ScenarioSpec {
  scenario_id: string;
  scenario_version: string;
  description: string;
  lifecycle_policy: "reuse_session" | "reset_fixture" | "restart_app" | "clear_persisted_state";
  steps: ScenarioStep[];
  assertions: ScenarioAssertion[];
  required_for_pass?: boolean;
}

export interface LatencyStats {
  samples: number;
  min_us: number;
  p50_us: number;
  p90_us: number;
  p95_us: number;
  p99_us: number;
  max_us: number;
  mean_us: number;
  stddev_us: number;
}

export interface MatchedBenchResult {
  mode: string;
  framework: string;
  steps: number;
  matched_op_count: number;
  elapsed_ms: number;
  t0_to_t1_p50_us: number;
  t1_to_t2_p50_us: number;
  t2_to_t3_p50_us: number;
  p50_us: number;
  p95_us: number;
  p99_us: number;
  max_us: number;
  mean_us: number;
  dropped_or_overwritten: number;
  process_rss_kib: number | null;
  t4_gpu_present_latency_ms: null;
}

export function computeLatencyStats(samplesUs: number[]): LatencyStats {
  if (!samplesUs.length) {
    return {
      samples: 0,
      min_us: 0,
      p50_us: 0,
      p90_us: 0,
      p95_us: 0,
      p99_us: 0,
      max_us: 0,
      mean_us: 0,
      stddev_us: 0,
    };
  }
  const sorted = [...samplesUs].sort((a, b) => a - b);
  const pick = (p: number): number => sorted[Math.min(sorted.length - 1, Math.round((sorted.length - 1) * p))] ?? 0;
  const mean = sorted.reduce((acc, v) => acc + v, 0) / sorted.length;
  const variance = sorted.reduce((acc, v) => acc + (v - mean) ** 2, 0) / sorted.length;
  return {
    samples: sorted.length,
    min_us: Math.round(sorted[0] ?? 0),
    p50_us: Math.round(pick(0.5)),
    p90_us: Math.round(pick(0.9)),
    p95_us: Math.round(pick(0.95)),
    p99_us: Math.round(pick(0.99)),
    max_us: Math.round(sorted[sorted.length - 1] ?? 0),
    mean_us: Math.round(mean * 10) / 10,
    stddev_us: Math.round(Math.sqrt(variance) * 10) / 10,
  };
}

function postJson(urlStr: string, headers: Record<string, string>, payload: string, allowSelfSignedLoopback: boolean): Promise<{ status: number; body: string }> {
  return new Promise((resolve, reject) => {
    const u = new URL(urlStr);
    const isHttps = u.protocol === "https:";
    const mod = isHttps ? https : http;
    const isLoopback = u.hostname === "127.0.0.1" || u.hostname === "localhost" || u.hostname === "::1";
    const req = mod.request(
      {
        hostname: u.hostname,
        port: u.port || (isHttps ? 443 : 80),
        path: u.pathname + u.search,
        method: "POST",
        headers: {
          ...headers,
          "Content-Length": Buffer.byteLength(payload, "utf8"),
        },
        ...(isHttps && allowSelfSignedLoopback && isLoopback ? { rejectUnauthorized: false } : {}),
      },
      (res) => {
        let body = "";
        res.setEncoding("utf8");
        res.on("data", (chunk) => {
          body += chunk;
        });
        res.on("error", reject);
        res.on("aborted", () => reject(new Error(`HTTP response aborted for ${urlStr}`)));
        res.on("end", () => resolve({ status: res.statusCode ?? 0, body }));
        res.on("close", () => {
          if (!res.complete) {
            reject(new Error(`HTTP response closed prematurely for ${urlStr}`));
          }
        });
      }
    );
    req.on("error", reject);
    req.write(payload);
    req.end();
  });
}

export class CavettoTestSdkClient {
  endpoint: string;
  token: string;
  principalId: string;
  leaseEpoch: number | null;
  allowSelfSignedLoopback: boolean;

  constructor({
    endpoint = "http://127.0.0.1:8787",
    token = "local-dev-token",
    principalId = "ts-sdk",
    allowSelfSignedLoopback = true,
  }: {
    endpoint?: string;
    token?: string;
    principalId?: string;
    allowSelfSignedLoopback?: boolean;
  } = {}) {
    this.endpoint = endpoint.replace(/\/+$/, "");
    this.token = token;
    this.principalId = principalId;
    this.leaseEpoch = null;
    this.allowSelfSignedLoopback = allowSelfSignedLoopback;
  }

  async call<T = unknown>(method: string, params: Record<string, unknown> = {}): Promise<RuntimeResponse<T>> {
    const payload = JSON.stringify({
      request_id: `ts-${crypto.randomUUID()}`,
      principal_id: this.principalId,
      lease_epoch: this.leaseEpoch,
      method,
      params,
    });
    const res = await postJson(
      `${this.endpoint}/runtime/v1/rpc`,
      {
        "Content-Type": "application/json",
        Authorization: `Bearer ${this.token}`,
      },
      payload,
      this.allowSelfSignedLoopback
    );
    if (res.status < 200 || res.status >= 300) {
      throw new Error(`HTTP ${res.status} calling ${method}: ${res.body}`);
    }
    return JSON.parse(res.body) as RuntimeResponse<T>;
  }

  async callTimed<T = unknown>(method: string, params: Record<string, unknown> = {}): Promise<{ response: RuntimeResponse<T>; rttUs: number }> {
    const t0 = process.hrtime.bigint();
    const response = await this.call<T>(method, params);
    const rttUs = Number((process.hrtime.bigint() - t0) / 1000n);
    return { response, rttUs };
  }

  async acquireController(ttlSecs = 600, role: LeaseRole = "controller"): Promise<number> {
    const res = await this.call<{ lease_epoch: number }>("session.lease.acquire", { role, ttlSecs });
    if (!res.ok || !res.data) throw new Error(`acquireController failed: ${JSON.stringify(res)}`);
    this.leaseEpoch = res.data.lease_epoch;
    return this.leaseEpoch;
  }

  status() { return this.call("session.status", {}); }
  appStatus() { return this.call("app.status", {}); }
  observe(opts: Record<string, unknown> = {}) { return this.call("ui.observe", opts); }
  diff(opts: Record<string, unknown> = {}) { return this.call("ui.diff", opts); }
  query(criteria: Record<string, unknown>) { return this.call("ui.query", criteria); }
  act(targetId: string, action = "click", value: unknown = undefined) {
    return this.call("host.input", { targetId, action, value });
  }
  actTimed(targetId: string, action = "click", value: unknown = undefined) {
    return this.callTimed("host.input", { targetId, action, value });
  }
  actAt(point: [number, number], action = "click", value: unknown = undefined) {
    return this.call("host.input", { point, action, value });
  }
  invoke(targetId: string, action = "click", value: unknown = undefined) {
    return this.call("framework.invoke", { targetId, action, value });
  }
  waitFor(cond: Record<string, unknown>) {
    return this.call("ui.wait", cond);
  }
  async waitForId(targetId: string, timeoutMs = 8000, state = "exists"): Promise<RuntimeResponse> {
    const res = await this.call("ui.wait", {
      id: targetId,
      state,
      ready: state !== "absent",
      timeoutMs,
    });
    if (!res.ok) {
      throw new Error(res.error?.message || `Timed out waiting for target '${targetId}' after ${timeoutMs}ms`);
    }
    const matched = (res.data as Record<string, unknown> | undefined)?.matched;
    return {
      ...res,
      data: {
        ...(res.data || {}),
        matches: matched ? [matched] : [],
      },
    };
  }
  reloadApp() { return this.call("app.reload", {}); }
  trace(filter: Record<string, unknown> = {}) { return this.call("trace.query", filter); }
  runScenario(scenario: ScenarioSpec) { return this.call("scenario.run", { scenario }); }
  capture() { return this.call("ui.capture_frame", {}); }
  readArtifact(relativeKey: string) { return this.call("evidence.artifact.read", { relativeKey }); }
  capList() { return this.call("capability.list", {}); }
  capInvoke(capabilityId: string, action = "probe", args: Record<string, unknown> = {}) {
    return this.call("capability.invoke", { capabilityId, action, args });
  }
  inspectCatalog() { return this.call("inspect.catalog", {}); }
  inspectExpand(handleId: string) { return this.call("inspect.expand", { handleId }); }
  grantCapability(capabilityId: string, scope: Record<string, unknown> = { kind: "persistent" }) {
    return this.call("capability.grant", { capabilityId, scope });
  }
  runMatchedBenchmark(steps = 30) {
    return this.call<MatchedBenchResult>("bench.run_matched", { steps });
  }
  clockSetMode(mode = "deterministic_test") {
    return this.call("test_control.clock.set_mode", { mode });
  }
  clockReset(startUs = 0, mode = "") {
    return this.call("test_control.clock.reset", { startUs, mode });
  }
  clockAdvance(deltaMs = 16.667) {
    return this.call("test_control.clock.advance", { deltaMs });
  }
  clockStepFrame(dtMs: number | null = null) {
    return this.call("test_control.clock.step_frame", { dtMs });
  }
  motionSnapshot(filter: Record<string, unknown> = {}) {
    return this.call("motion.snapshot", filter);
  }
  motionGraph() {
    return this.call("motion.graph", {});
  }
  motionTrace(limit = 200) {
    return this.call("motion.trace", { limit });
  }
  motionEvaluate(spec: Record<string, unknown>) {
    return this.call("motion.evaluate", { spec });
  }
  motionReport(spec: Record<string, unknown>) {
    return this.call("motion.report", { spec });
  }
  uiTrajectory(steps: unknown[]) {
    return this.call("ui.trajectory", { steps });
  }
  renderStats() {
    return this.call("render.stats", {});
  }
  setRenderBlurOverride(algorithm: "auto" | "gaussian" | "dual_kawase") {
    return this.call("render.set_blur_override", { algorithm });
  }
  sessionCapabilities() { return this.call("session.capabilities", {}); }
  stateList() { return this.call("state.list", {}); }
  stateRead(providerId: string) { return this.call("state.read", { providerId }); }
  stateEdit(params: Record<string, unknown>) { return this.call("state.edit", params); }
  stateDispatch(storeId: string, action: Record<string, unknown>, extra: Record<string, unknown> = {}) {
    return this.call("state.dispatch", { storeId, action, ...extra });
  }
  fixtureList() { return this.call("fixture.list", {}); }
  fixtureApply(fixtureId: string, data: Record<string, unknown> = {}, scope = "session") {
    return this.call("fixture.apply", { fixtureId, data, scope });
  }
  fixtureRemove(fixtureId: string) { return this.call("fixture.remove", { fixtureId }); }
  mockList(portId?: string) { return this.call("mock.list", portId ? { portId } : {}); }
  mockInstall(spec: Record<string, unknown>) { return this.call("mock.install", spec); }
  mockRemove(overrideId: string) { return this.call("mock.remove", { overrideId }); }
  interventionList() { return this.call("intervention.list", {}); }
  interventionRollback(interventionId: string, expectedRevision?: number) {
    return this.call("intervention.rollback", { interventionId, expectedRevision });
  }
  appUpdateStatus() { return this.call("app.update.status", {}); }
  appUpdateReload(params: Record<string, unknown> = {}) { return this.call("app.update.reload", params); }
  appUpdateModule(params: Record<string, unknown>) { return this.call("app.update.module", params); }
  debugEvalFrame(pauseId: string, frameIndex: number, expression: string, expectedCodeRevision?: string) {
    return this.call("debug.eval_frame", { pauseId, frameIndex, expression, expectedCodeRevision });
  }
  recordStart(params: Record<string, unknown> = {}) { return this.call("record.start", params); }
  recordStop() { return this.call("record.stop", {}); }
  recordList() { return this.call("record.list", {}); }
  recordInspect(recordingId: string) { return this.call("record.inspect", { recordingId }); }
  replayOpen(recordingId: string, overrides?: unknown) { return this.call("replay.open", { recordingId, overrides }); }
  replaySeek(replayId: string, seq: number) { return this.call("replay.seek", { replayId, seq }); }
  replayStep(replayId: string) { return this.call("replay.step", { replayId }); }
  replayInspect(replayId: string, query?: string) { return this.call("replay.inspect", { replayId, query }); }
  replayDiff(replayId: string) { return this.call("replay.diff", { replayId }); }
  replayFork(replayId: string, overrides: unknown, seekSeq?: number) {
    return this.call("replay.fork", { replayId, overrides, seekSeq });
  }
  replayClose(replayId: string) { return this.call("replay.close", { replayId }); }
  coverageRecord(params: Record<string, unknown>) { return this.call("coverage.record", params); }
  coverageReport(featureId?: string) { return this.call("coverage.report", featureId ? { featureId } : {}); }
  coverageGaps(featureId?: string) { return this.call("coverage.gaps", featureId ? { featureId } : {}); }
  coverageExplain(target: string) { return this.call("coverage.explain", { target }); }

  async runDebugFirstTest(
    opts: { suiteName: string; testName: string },
    fn: (ctx: {
      runId: string;
      attemptId: string;
      step: <T>(name: string, body: () => Promise<T>) => Promise<T>;
    }) => Promise<void>
  ) {
    const startRes = await this.call<{ run?: { run_id?: string } }>("test.start", { suiteId: opts.suiteName, testName: opts.testName });
    if (!startRes.ok || !startRes.data?.run?.run_id) {
      throw new Error(`test.start failed: ${startRes.error?.message || JSON.stringify(startRes)}`);
    }
    const runId = startRes.data.run.run_id as string;
    const attRes = await this.call<{ attempt?: { attempt_id?: string } }>("test.attempt", { runId });
    if (!attRes.ok || !attRes.data?.attempt?.attempt_id) {
      throw new Error(`test.attempt failed: ${attRes.error?.message || JSON.stringify(attRes)}`);
    }
    const attemptId = attRes.data.attempt.attempt_id as string;

    let failed = false;
    try {
      await fn({
        runId,
        attemptId,
        step: async (name, body) => {
          const sb = await this.call<{ step?: { step_id?: string } }>("test.step_begin", { runId, attemptId, label: name });
          const stepId = sb.data?.step?.step_id as string | undefined;
          if (!sb.ok || !stepId) {
            failed = true;
            throw new Error(`test.step_begin('${name}') failed: ${sb.error?.message || JSON.stringify(sb)}`);
          }
          try {
            const out = await body();
            const se = await this.call("test.step_end", {
              runId,
              stepId,
              passed: true,
              receipt: { stepName: name, completed: true },
            });
            if (!se.ok) {
              failed = true;
              throw new Error(`test.step_end('${name}') failed: ${se.error?.message || JSON.stringify(se)}`);
            }
            return out;
          } catch (err: unknown) {
            failed = true;
            const se = await this.call("test.step_end", {
              runId,
              stepId,
              passed: false,
              diagnostics: { message: describeError(err) },
            });
            if (!se.ok) {
              throw new Error(
                `step '${name}' failed (${describeError(err)}) and test.step_end failed: ${se.error?.message || JSON.stringify(se)}`
              );
            }
            throw err;
          }
        },
      });
    } catch (err) {
      failed = true;
      const finErr = await this.call("test.finish", { runId, passed: false });
      if (!finErr.ok) {
        throw new Error(
          `test run failed (${describeError(err)}) and test.finish failed: ${finErr.error?.message || JSON.stringify(finErr)}`
        );
      }
      throw err;
    }
    const finRes = await this.call("test.finish", { runId, passed: !failed });
    if (!finRes.ok) {
      throw new Error(`test.finish failed: ${finRes.error?.message || JSON.stringify(finRes)}`);
    }
    return this.call("test.inspect", { runId });
  }
}
