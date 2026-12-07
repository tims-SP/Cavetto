import crypto from "node:crypto";
import http from "node:http";
import https from "node:https";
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
  const pick = (p) => sorted[Math.min(sorted.length - 1, Math.round((sorted.length - 1) * p))];
  const mean = sorted.reduce((acc, v) => acc + v, 0) / sorted.length;
  const variance = sorted.reduce((acc, v) => acc + (v - mean) ** 2, 0) / sorted.length;
  return {
    samples: sorted.length,
    min_us: Math.round(sorted[0]),
    p50_us: Math.round(pick(0.5)),
    p90_us: Math.round(pick(0.9)),
    p95_us: Math.round(pick(0.95)),
    p99_us: Math.round(pick(0.99)),
    max_us: Math.round(sorted[sorted.length - 1]),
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
  observe() {
    return this.call("ui.observe", {});
  }
  query(criteria) {
    return this.call("ui.query", criteria);
  }
  act(targetId, action = "click", value = void 0) {
    return this.call("ui.act", { targetId, action, value });
  }
  actTimed(targetId, action = "click", value = void 0) {
    return this.callTimed("ui.act", { targetId, action, value });
  }
  async waitForId(targetId, timeoutMs = 8e3, pollMs = 50) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const q = await this.query({ id: targetId });
      if (q.ok && q.data?.matches?.length) return q;
      await new Promise((r) => setTimeout(r, pollMs));
    }
    throw new Error(`Timed out waiting for target '${targetId}' after ${timeoutMs}ms`);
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
}
export {
  CavettoTestSdkClient,
  computeLatencyStats
};
