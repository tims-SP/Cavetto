import crypto from "node:crypto";
import http from "node:http";
import https from "node:https";
function describeError(err) {
  if (typeof err === "object" && err !== null && "message" in err) {
    const message = err.message;
    if (message) return String(message);
  }
  return String(err);
}
function computeLatencyStats(samplesUs) {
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
      stddev_us: 0
    };
  }
  const sorted = [...samplesUs].sort((a, b) => a - b);
  const pick = (p) => sorted[Math.min(sorted.length - 1, Math.round((sorted.length - 1) * p))] ?? 0;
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
    stddev_us: Math.round(Math.sqrt(variance) * 10) / 10
  };
}
function postJson(urlStr, headers, payload, allowSelfSignedLoopback) {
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
          "Content-Length": Buffer.byteLength(payload, "utf8")
        },
        ...isHttps && allowSelfSignedLoopback && isLoopback ? { rejectUnauthorized: false } : {}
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
class CavettoTestSdkClient {
  endpoint;
  token;
  principalId;
  leaseEpoch;
  allowSelfSignedLoopback;
  constructor({
    endpoint = "http://127.0.0.1:8787",
    token = "local-dev-token",
    principalId = "ts-sdk",
    allowSelfSignedLoopback = true
  } = {}) {
    this.endpoint = endpoint.replace(/\/+$/, "");
    this.token = token;
    this.principalId = principalId;
    this.leaseEpoch = null;
    this.allowSelfSignedLoopback = allowSelfSignedLoopback;
  }
  async call(method, params = {}) {
    const payload = JSON.stringify({
      request_id: `ts-${crypto.randomUUID()}`,
      principal_id: this.principalId,
      lease_epoch: this.leaseEpoch,
      method,
      params
    });
    const res = await postJson(
      `${this.endpoint}/runtime/v1/rpc`,
      {
        "Content-Type": "application/json",
        Authorization: `Bearer ${this.token}`
      },
      payload,
      this.allowSelfSignedLoopback
    );
    if (res.status < 200 || res.status >= 300) {
      throw new Error(`HTTP ${res.status} calling ${method}: ${res.body}`);
    }
    return JSON.parse(res.body);
  }
  async callTimed(method, params = {}) {
    const t0 = process.hrtime.bigint();
    const response = await this.call(method, params);
    const rttUs = Number((process.hrtime.bigint() - t0) / 1000n);
    return { response, rttUs };
  }
  async acquireController(ttlSecs = 600, role = "controller") {
    const res = await this.call("session.lease.acquire", { role, ttlSecs });
    if (!res.ok || !res.data) throw new Error(`acquireController failed: ${JSON.stringify(res)}`);
    this.leaseEpoch = res.data.lease_epoch;
    return this.leaseEpoch;
  }
  status() {
    return this.call("session.status", {});
  }
  appStatus() {
    return this.call("app.status", {});
  }
  observe(opts = {}) {
    return this.call("ui.observe", opts);
  }
  diff(opts = {}) {
    return this.call("ui.diff", opts);
  }
  query(criteria) {
    return this.call("ui.query", criteria);
  }
  act(targetId, action = "click", value = void 0) {
    return this.call("host.input", { targetId, action, value });
  }
  actTimed(targetId, action = "click", value = void 0) {
    return this.callTimed("host.input", { targetId, action, value });
  }
  actAt(point, action = "click", value = void 0) {
    return this.call("host.input", { point, action, value });
  }
  invoke(targetId, action = "click", value = void 0) {
    return this.call("framework.invoke", { targetId, action, value });
  }
  waitFor(cond) {
    return this.call("ui.wait", cond);
  }
  async waitForId(targetId, timeoutMs = 8e3, state = "exists") {
    const res = await this.call("ui.wait", {
      id: targetId,
      state,
      ready: state !== "absent",
      timeoutMs
    });
    if (!res.ok) {
      throw new Error(res.error?.message || `Timed out waiting for target '${targetId}' after ${timeoutMs}ms`);
    }
    const matched = res.data?.matched;
    return {
      ...res,
      data: {
        ...res.data || {},
        matches: matched ? [matched] : []
      }
    };
  }
  reloadApp() {
    return this.call("app.reload", {});
  }
  trace(filter = {}) {
    return this.call("trace.query", filter);
  }
  runScenario(scenario) {
    return this.call("scenario.run", { scenario });
  }
  capture() {
    return this.call("ui.capture_frame", {});
  }
  readArtifact(relativeKey) {
    return this.call("evidence.artifact.read", { relativeKey });
  }
  capList() {
    return this.call("capability.list", {});
  }
  capInvoke(capabilityId, action = "probe", args = {}) {
    return this.call("capability.invoke", { capabilityId, action, args });
  }
  inspectCatalog() {
    return this.call("inspect.catalog", {});
  }
  inspectExpand(handleId) {
    return this.call("inspect.expand", { handleId });
  }
  grantCapability(capabilityId, scope = { kind: "persistent" }) {
    return this.call("capability.grant", { capabilityId, scope });
  }
  runMatchedBenchmark(steps = 30) {
    return this.call("bench.run_matched", { steps });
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
  clockStepFrame(dtMs = null) {
    return this.call("test_control.clock.step_frame", { dtMs });
  }
  motionSnapshot(filter = {}) {
    return this.call("motion.snapshot", filter);
  }
  motionGraph() {
    return this.call("motion.graph", {});
  }
  motionTrace(limit = 200) {
    return this.call("motion.trace", { limit });
  }
  motionEvaluate(spec) {
    return this.call("motion.evaluate", { spec });
  }
  motionReport(spec) {
    return this.call("motion.report", { spec });
  }
  uiTrajectory(steps) {
    return this.call("ui.trajectory", { steps });
  }
  renderStats() {
    return this.call("render.stats", {});
  }
  setRenderBlurOverride(algorithm) {
    return this.call("render.set_blur_override", { algorithm });
  }
  sessionCapabilities() {
    return this.call("session.capabilities", {});
  }
  stateList() {
    return this.call("state.list", {});
  }
  stateRead(providerId) {
    return this.call("state.read", { providerId });
  }
  stateEdit(params) {
    return this.call("state.edit", params);
  }
  stateDispatch(storeId, action, extra = {}) {
    return this.call("state.dispatch", { storeId, action, ...extra });
  }
  fixtureList() {
    return this.call("fixture.list", {});
  }
  fixtureApply(fixtureId, data = {}, scope = "session") {
    return this.call("fixture.apply", { fixtureId, data, scope });
  }
  fixtureRemove(fixtureId) {
    return this.call("fixture.remove", { fixtureId });
  }
  mockList(portId) {
    return this.call("mock.list", portId ? { portId } : {});
  }
  mockInstall(spec) {
    return this.call("mock.install", spec);
  }
  mockRemove(overrideId) {
    return this.call("mock.remove", { overrideId });
  }
  interventionList() {
    return this.call("intervention.list", {});
  }
  interventionRollback(interventionId, expectedRevision) {
    return this.call("intervention.rollback", { interventionId, expectedRevision });
  }
  appUpdateStatus() {
    return this.call("app.update.status", {});
  }
  appUpdateReload(params = {}) {
    return this.call("app.update.reload", params);
  }
  appUpdateModule(params) {
    return this.call("app.update.module", params);
  }
  debugEvalFrame(pauseId, frameIndex, expression, expectedCodeRevision) {
    return this.call("debug.eval_frame", { pauseId, frameIndex, expression, expectedCodeRevision });
  }
  recordStart(params = {}) {
    return this.call("record.start", params);
  }
  recordStop() {
    return this.call("record.stop", {});
  }
  recordList() {
    return this.call("record.list", {});
  }
  recordInspect(recordingId) {
    return this.call("record.inspect", { recordingId });
  }
  replayOpen(recordingId, overrides) {
    return this.call("replay.open", { recordingId, overrides });
  }
  replaySeek(replayId, seq) {
    return this.call("replay.seek", { replayId, seq });
  }
  replayStep(replayId) {
    return this.call("replay.step", { replayId });
  }
  replayInspect(replayId, query) {
    return this.call("replay.inspect", { replayId, query });
  }
  replayDiff(replayId) {
    return this.call("replay.diff", { replayId });
  }
  replayFork(replayId, overrides, seekSeq) {
    return this.call("replay.fork", { replayId, overrides, seekSeq });
  }
  replayClose(replayId) {
    return this.call("replay.close", { replayId });
  }
  coverageRecord(params) {
    return this.call("coverage.record", params);
  }
  coverageReport(featureId) {
    return this.call("coverage.report", featureId ? { featureId } : {});
  }
  coverageGaps(featureId) {
    return this.call("coverage.gaps", featureId ? { featureId } : {});
  }
  coverageExplain(target) {
    return this.call("coverage.explain", { target });
  }
  async runDebugFirstTest(opts, fn) {
    const startRes = await this.call("test.start", { suiteId: opts.suiteName, testName: opts.testName });
    if (!startRes.ok || !startRes.data?.run?.run_id) {
      throw new Error(`test.start failed: ${startRes.error?.message || JSON.stringify(startRes)}`);
    }
    const runId = startRes.data.run.run_id;
    const attRes = await this.call("test.attempt", { runId });
    if (!attRes.ok || !attRes.data?.attempt?.attempt_id) {
      throw new Error(`test.attempt failed: ${attRes.error?.message || JSON.stringify(attRes)}`);
    }
    const attemptId = attRes.data.attempt.attempt_id;
    let failed = false;
    try {
      await fn({
        runId,
        attemptId,
        step: async (name, body) => {
          const sb = await this.call("test.step_begin", { runId, attemptId, label: name });
          const stepId = sb.data?.step?.step_id;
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
              receipt: { stepName: name, completed: true }
            });
            if (!se.ok) {
              failed = true;
              throw new Error(`test.step_end('${name}') failed: ${se.error?.message || JSON.stringify(se)}`);
            }
            return out;
          } catch (err) {
            failed = true;
            const se = await this.call("test.step_end", {
              runId,
              stepId,
              passed: false,
              diagnostics: { message: describeError(err) }
            });
            if (!se.ok) {
              throw new Error(
                `step '${name}' failed (${describeError(err)}) and test.step_end failed: ${se.error?.message || JSON.stringify(se)}`
              );
            }
            throw err;
          }
        }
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
export {
  CavettoTestSdkClient,
  computeLatencyStats
};
