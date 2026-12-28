/** Read-only cursor; sequence is decimal text to preserve the full u64 watermark. */
export interface MotionWatchCursor {
  generationId: string;
  sequence: string;
  trackId: string | null;
  stateDigest: string;
}
/** Selection shared by motion comparison and the baseline snapshot. */
export interface MotionCompareOptions {
  trackId?: string;
}

export interface MotionWatchOptions {
  trackId?: string;
  after?: MotionWatchCursor;
  limit?: number;
}

// Spec: docs/specs/evidence-replay-and-testing.md, docs/specs/dev-runtime-control-plane.md (CON-TEST-CONTROL, CON-TEST-HOOKS-AND-ROUTES, CTR-TEST-RUN-0.1, CTR-DEBUG-FIRST-TEST-0.1)
/**
 * Unified TypeScript Test SDK client over the single Rust Development Runtime RPC protocol.
 * Supports both loopback HTTP and self-signed loopback HTTPS (`--tls`), layered latency
 * statistics (`p50/p95/p99/max/mean/stddev`), 20x Scenario replay, and `bench.run_matched`.
 */
import crypto from "node:crypto";
import http from "node:http";
import https from "node:https";

function rpcFailure(res: RuntimeResponse, token: string): string {
  const detail = res.error?.message || res.error?.code || res.summary || "Invalid RPC response";
  return detail.replaceAll(token, "[REDACTED]");
}

function describeError(err: unknown): string {
  if (typeof err === "object" && err !== null && "message" in err) {
    const message = (err as { message?: unknown }).message;
    if (message) return String(message);
  }
  return String(err);
}

/** Lease role granted to a controller over the development runtime session. */
export type LeaseRole = "observer" | "controller" | "owner";

/** Standard envelope returned by every Development Runtime RPC method. */
export interface RuntimeResponse<T = unknown> {
  ok: boolean;
  summary?: string;
  data?: T;
  diagnostics?: unknown[];
  error?: { code?: string; message?: string; retryable?: boolean };
}

/** Host outcome and operation receipt returned by the host.input RPC. */
export interface HostInputResult {
  receipt: {
    operation_id: string;
    trace_id: string;
    span_id: string;
    overall_ok: boolean;
    stages: Record<string, { status: string; frame_id: string | null; scene_revision: number | null }>;
  };
  outcome: {
    route: "host_input";
    eventDispatched: boolean;
    routedPublicId: string | null;
    sequence: number;
    sceneRevision: number;
    frameId: string | null;
    frameChanged: boolean;
  };
  sceneRevision: number;
  frameId: string | null;
}

/** A control dispatch verified against the corresponding host.input result. */
export interface HostInputDispatch {
  backend: string;
  generationId: string;
  inputKind: string;
  sessionId: string;
  storeSequence: number;
  targetId: string | null;
}

interface DispatchEvent {
  store_sequence: number;
  envelope: {
    envelope_version: number;
    payload_version: number;
    event_name: string;
    record_kind: string;
    producer: { kind: string };
    origin: { actor: string };
    context: {
      session_id: string;
      generation_id: string;
      operation_id: string;
      trace: { trace_id: string; span_id: string };
    };
    payload: {
      input_kind: string;
      backend: string;
      host_event_id: string;
      target_element_id?: string;
      scene_revision: number;
    };
  };
}

/** Single recorded input step in a reusable scenario. */
export interface ScenarioStep {
  action:
    | "click" | "double_click" | "input" | "type" | "toggle" | "change" | "dismiss"
    | "pointer_down" | "pointer_move" | "pointer_up" | "key_down" | "scroll"
    | "clock_mode" | "clock_advance" | "clock_step" | "trajectory" | "navigate";
  target_id?: string;
  point?: [number, number];
  anchor?: "center" | "top_left" | "top" | "top_right" | "left" | "right" | "bottom_left" | "bottom" | "bottom_right";
  offset?: [number, number];
  route?: "host_input" | "framework_invoke";
  value?: unknown;
}

/** Previous process observed by the supervisor. The runtime verifies the restart. */
export interface ScenarioRunOptions {
  restartFrom?: {
    pid: number;
    sessionId: string;
    processInstanceId: string;
    leaseEpoch?: number;
  };
}

/** Assertion evaluated after a scenario run. */
export interface ScenarioAssertion {
  assertion_id: string;
  target_id: string;
  kind: "element_exists" | "text_equals" | "dependency_calls_at_least";
  expected: unknown;
}

/** Declarative scenario executed through `scenario.run`. */
export interface ScenarioSpec {
  scenario_id: string;
  scenario_version: string;
  description: string;
  lifecycle_policy: "reuse_session" | "reset_fixture" | "restart_app" | "clear_persisted_state";
  steps: ScenarioStep[];
  assertions: ScenarioAssertion[];
  required_for_pass?: boolean;
}

/** Aggregated latency statistics expressed in microseconds. */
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

/** Result returned by the matched-operation benchmark protocol. */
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

/**
 * Computes min/max/percentile/mean/stddev latency statistics from raw samples.
 *
 * @param samplesUs - Latency samples in microseconds.
 * @returns Aggregated latency statistics in microseconds.
 */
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

/**
 * Client for the Development Runtime RPC protocol.
 *
 * The client owns the controller lease epoch and posts JSON envelopes to the
 * runtime endpoint, optionally accepting self-signed loopback TLS certificates.
 */
export class CavettoTestSdkClient {
  endpoint: string;
  /** The active bearer credential. Excluded from ordinary JSON and console output. */
  token: string;
  principalId: string;
  leaseEpoch: number | null;
  allowSelfSignedLoopback: boolean;

  /**
   * Creates a client bound to a development runtime endpoint.
   *
   * @param options - Endpoint, bearer token, principal identity, and TLS policy.
   *   An omitted token is read from CAVETTO_DEV_RUNTIME_TOKEN.
   * @throws If no usable bearer credential was supplied.
   */
  constructor({
    endpoint = "http://127.0.0.1:8787",
    token = process.env.CAVETTO_DEV_RUNTIME_TOKEN,
    principalId = "ts-sdk",
    allowSelfSignedLoopback = true,
  }: {
    endpoint?: string;
    token?: string;
    principalId?: string;
    allowSelfSignedLoopback?: boolean;
  } = {}) {
    if (typeof token !== "string" || !/^[\x21-\x7e]{1,1024}$/.test(token)) {
      throw new Error("Provide 1-1024 visible ASCII characters as token or set CAVETTO_DEV_RUNTIME_TOKEN");
    }
    this.endpoint = endpoint.replace(/\/+$/, "");
    this.token = token;
    Object.defineProperty(this, "token", { enumerable: false });
    this.principalId = principalId;
    this.leaseEpoch = null;
    this.allowSelfSignedLoopback = allowSelfSignedLoopback;
  }

  /**
   * Invokes one raw Development Runtime RPC method.
   *
   * @param method - RPC method name.
   * @param params - RPC parameter object.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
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
      throw new Error(`HTTP ${res.status} calling ${method}`);
    }
    try {
      return JSON.parse(res.body) as RuntimeResponse<T>;
    } catch {
      // Never include a response body in a diagnostic. A proxy may have echoed
      // the request's Authorization header into an HTML or JSON error page.
      throw new Error("Invalid JSON response calling " + method);
    }
  }

  /**
   * Invokes an RPC method and measures round-trip time.
   *
   * @param method - RPC method name.
   * @param params - RPC parameter object.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  async callTimed<T = unknown>(method: string, params: Record<string, unknown> = {}): Promise<{ response: RuntimeResponse<T>; rttUs: number }> {
    const t0 = process.hrtime.bigint();
    const response = await this.call<T>(method, params);
    const rttUs = Number((process.hrtime.bigint() - t0) / 1000n);
    return { response, rttUs };
  }

  /**
   * Acquires a session controller lease and stores its epoch on this client.
   *
   * @param ttlSecs - Lease lifetime in seconds.
   * @param role - Lease role to request.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  async acquireController(ttlSecs = 600, role: LeaseRole = "controller"): Promise<number> {
    const res = await this.call<{ lease_epoch: number }>("session.lease.acquire", { role, ttlSecs });
    if (!res.ok || !res.data) throw new Error(`acquireController failed: ${rpcFailure(res, this.token)}`);
    this.leaseEpoch = res.data.lease_epoch;
    return this.leaseEpoch;
  }

  /**
   * Queries the current session status.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  status() { return this.call("session.status", {}); }
  /**
   * Queries the active application status.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  appStatus() { return this.call("app.status", {}); }
  /**
   * Requests a UI observe snapshot.
   *
   * @param opts - Test suite and test names.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  observe(opts: Record<string, unknown> = {}) { return this.call("ui.observe", opts); }
  /**
   * Requests a UI diff snapshot.
   *
   * @param opts - Test suite and test names.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  diff(opts: Record<string, unknown> = {}) { return this.call("ui.diff", opts); }
  /**
   * Queries UI targets matching the supplied criteria.
   *
   * @param criteria - Target query criteria.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  query(criteria: Record<string, unknown>) { return this.call("ui.query", criteria); }
  /**
   * Dispatches a host input action against a target id.
   *
   * @param targetId - Target identifier.
   * @param action - Action name.
   * @param value - Optional action value.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  act(targetId: string, action = "click", value: unknown = undefined) {
    return this.call<HostInputResult>("host.input", { targetId, action, value });
  }
  /**
   * Dispatches a host input action and measures round-trip time.
   *
   * @param targetId - Target identifier.
   * @param action - Action name.
   * @param value - Optional action value.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  actTimed(targetId: string, action = "click", value: unknown = undefined) {
    return this.callTimed<HostInputResult>("host.input", { targetId, action, value });
  }
  /**
   * Dispatches a host input action at viewport coordinates.
   *
   * @param point - Viewport coordinates for the input.
   * @param action - Action name.
   * @param value - Optional action value.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  actAt(point: [number, number], action = "click", value: unknown = undefined) {
    return this.call<HostInputResult>("host.input", { point, action, value });
  }
  /**
   * Invokes a framework handler directly on a target id.
   *
   * @param targetId - Target identifier.
   * @param action - Action name.
   * @param value - Optional action value.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  invoke(targetId: string, action = "click", value: unknown = undefined) {
    return this.call("framework.invoke", { targetId, action, value });
  }
  /**
   * Waits for a UI condition described by the supplied query.
   *
   * @param cond - Wait condition query.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  waitFor(cond: Record<string, unknown>) {
    return this.call("ui.wait", cond);
  }
  /**
   * Waits for a target id to reach the requested state.
   *
   * @param targetId - Target identifier.
   * @param timeoutMs - Timeout in milliseconds.
   * @param state - Expected target state.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  async waitForId(targetId: string, timeoutMs = 8000, state = "exists"): Promise<RuntimeResponse> {
    const res = await this.call("ui.wait", {
      id: targetId,
      state,
      ready: state !== "absent",
      timeoutMs,
    });
    if (!res.ok) {
      const detail = res.error?.message || `Timed out waiting for target '${targetId}' after ${timeoutMs}ms`;
      throw new Error(detail.replaceAll(this.token, "[REDACTED]"));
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
  /**
   * Reloads the current application bundle.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  reloadApp() { return this.call("app.reload", {}); }
  /**
   * Queries runtime trace records.
   *
   * @param filter - Filter options.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  trace(filter: Record<string, unknown> = {}) { return this.call("trace.query", filter); }

  /**
   * Verifies that exactly one dispatch is linked to a successful control input.
   * Dispatch does not imply that a frame was drawn or presented.
   *
   * @param input - Data from act, actAt or actTimed.
   * @returns The correlated dispatch and the backend reported by the host.
   * @throws If the RPC fails, evidence is missing, duplicated or inconsistent,
   * or the host returns a different version of the evidence contract.
   */
  async traceHostInput(input: HostInputResult): Promise<HostInputDispatch> {
    const { receipt, outcome } = input;
    if (!receipt?.overall_ok || !receipt.operation_id || !receipt.trace_id || !receipt.span_id ||
        !outcome?.eventDispatched || outcome.route !== "host_input") {
      throw new Error("Expected a successful host.input operation");
    }
    const eventName = "host.input.dispatched";
    const response = await this.call<{ events: DispatchEvent[] }>("trace.query", {
      operationId: receipt.operation_id, eventName, limit: 2,
    });
    if (!response.ok) throw new Error(rpcFailure(response, this.token));
    const events = response.data?.events;
    const event = events?.[0];
    const record = event?.envelope;
    const ctx = record?.context;
    const payload = record?.payload;
    if (!Array.isArray(events) || events.length !== 1 || !event ||
        !Number.isSafeInteger(event.store_sequence) || event.store_sequence < 1 ||
        record?.envelope_version !== 2 || record.payload_version !== 1 ||
        record.record_kind !== "event" || record.event_name !== eventName ||
        record.producer?.kind !== "host" || record.origin?.actor !== "agent" ||
        ctx?.operation_id !== receipt.operation_id || ctx.trace?.trace_id !== receipt.trace_id ||
        ctx.trace.span_id !== receipt.span_id || !ctx.generation_id || !ctx.session_id ||
        !payload?.input_kind || !payload.backend ||
        payload.host_event_id !== String(outcome.sequence) ||
        payload.scene_revision !== input.sceneRevision || outcome.sceneRevision !== input.sceneRevision ||
        (payload.target_element_id ?? null) !== outcome.routedPublicId) {
      throw new Error("Missing or inconsistent host.input.dispatched evidence");
    }
    return {
      backend: payload.backend,
      generationId: ctx.generation_id,
      inputKind: payload.input_kind,
      sessionId: ctx.session_id,
      storeSequence: event.store_sequence,
      targetId: payload.target_element_id ?? null,
    };
  }
  /**
   * Runs a declarative scenario specification.
   *
   * @param scenario - Scenario specification.
   * @param options - For restart_app, supply the previous identity after supervising a real restart.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  runScenario(scenario: ScenarioSpec, { restartFrom }: ScenarioRunOptions = {}) {
    if (restartFrom === undefined) return this.call("scenario.run", { scenario });
    const { pid, sessionId, processInstanceId, leaseEpoch } = restartFrom;
    return this.call("scenario.run", {
      scenario, restartFrom: { pid, sessionId, processInstanceId, leaseEpoch },
    });
  }
  /**
   * Captures the current UI frame.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  capture() { return this.call("ui.capture_frame", {}); }
  /**
   * Reads a runtime evidence artifact by relative key.
   *
   * @param relativeKey - Evidence artifact key.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  readArtifact(relativeKey: string) { return this.call("evidence.artifact.read", { relativeKey }); }
  /**
   * Lists registered capabilities.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  capList() { return this.call("capability.list", {}); }
  /**
   * Invokes a capability action with arguments.
   *
   * @param capabilityId - Capability identifier.
   * @param action - Action name.
   * @param args - Capability arguments.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  capInvoke(capabilityId: string, action = "probe", args: Record<string, unknown> = {}) {
    return this.call("capability.invoke", { capabilityId, action, args });
  }
  /**
   * Queries the runtime inspection catalog.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  inspectCatalog() { return this.call("inspect.catalog", {}); }
  /**
   * Expands a generation-scoped inspection handle with bounded, redacted pagination.
   *
   * @param handleId - Handle from inspect.read or a prior expanded value; invalid after its generation retires.
   * @param page - Zero-based offset and page size. Runtime defaults to 0/50 and clamps limit to 1..100.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  inspectExpand(handleId: string, page: { offset?: number; limit?: number } = {}) {
    return this.call("inspect.expand", { handleId, ...page });
  }
  /**
   * Grants a capability with the supplied scope.
   *
   * @param capabilityId - Capability identifier.
   * @param scope - Capability or fixture scope.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  grantCapability(capabilityId: string, scope: Record<string, unknown> = { kind: "persistent" }) {
    return this.call("capability.grant", { capabilityId, scope });
  }
  /**
   * Runs the matched-operation latency benchmark.
   *
   * @param steps - Benchmark or trajectory steps.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  runMatchedBenchmark(steps = 30) {
    return this.call<MatchedBenchResult>("bench.run_matched", { steps });
  }
  /**
   * Sets the deterministic test clock mode.
   *
   * @param mode - Mode identifier.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  clockSetMode(mode = "deterministic_test") {
    return this.call("test_control.clock.set_mode", { mode });
  }
  /**
   * Resets the test clock to a starting time and mode.
   *
   * @param startUs - Initial clock time in microseconds.
   * @param mode - Mode identifier.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  clockReset(startUs = 0, mode = "") {
    return this.call("test_control.clock.reset", { startUs, mode });
  }
  /**
   * Advances the test clock by a delta in milliseconds.
   *
   * @param deltaMs - Clock delta in milliseconds.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  clockAdvance(deltaMs = 16.667) {
    return this.call("test_control.clock.advance", { deltaMs });
  }
  /**
   * Steps the test clock by one frame.
   *
   * @param dtMs - Frame delta in null/milliseconds.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  clockStepFrame(dtMs: number | null = null) {
    return this.call("test_control.clock.step_frame", { dtMs });
  }
  /**
   * Queries a motion state snapshot.
   *
   * @param filter - Filter options.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  motionSnapshot(filter: Record<string, unknown> = {}) {
    return this.call("motion.snapshot", filter);
  }
  /** Compare a raw snapshot or successful snapshot response; omit trackId for all tracks. */
  motionCompare(baseline: RuntimeResponse | Record<string, unknown>, options: MotionCompareOptions = {}) {
    return this.call("motion.compare", {
      baseline,
      ...(options.trackId === undefined ? {} : { trackId: options.trackId }),
    });
  }
  /**
   * Queries the motion dependency graph.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  motionGraph() {
    return this.call("motion.graph", {});
  }
  /** Read one cursor page; subsequent polls return only new trace events or changed track state. */
  motionWatch(options: MotionWatchOptions = {}) {
    return this.call("motion.watch", { ...options });
  }
  /**
   * Queries recent motion trace records.
   *
   * @param limit - Maximum result count.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  motionTrace(limit = 200) {
    return this.call("motion.trace", { limit });
  }
  /**
   * Evaluates a motion specification.
   *
   * @param spec - Motion specification.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  motionEvaluate(spec: Record<string, unknown>) {
    return this.call("motion.evaluate", { spec });
  }
  /**
   * Produces a motion report for a specification.
   *
   * @param spec - Motion specification.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  motionReport(spec: Record<string, unknown>) {
    return this.call("motion.report", { spec });
  }
  /**
   * Requests UI trajectory data for the supplied steps.
   *
   * @param steps - Benchmark or trajectory steps.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  uiTrajectory(steps: unknown[]) {
    return this.call("ui.trajectory", { steps });
  }
  /**
   * Queries renderer statistics.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  renderStats() {
    return this.call("render.stats", {});
  }
  /**
   * Lists session capabilities.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  sessionCapabilities() { return this.call("session.capabilities", {}); }
  /**
   * Lists registered state providers.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  stateList() { return this.call("state.list", {}); }
  /**
   * Reads the state exposed by one provider.
   *
   * @param providerId - State provider id.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  stateRead(providerId: string) { return this.call("state.read", { providerId }); }
  /**
   * Applies a state edit operation.
   *
   * @param params - RPC parameter object.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  stateEdit(params: Record<string, unknown>) { return this.call("state.edit", params); }
  /**
   * Dispatches an action through a named state store.
   *
   * @param storeId - Store identifier.
   * @param action - Action name.
   * @param extra - Additional dispatch parameters.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  stateDispatch(storeId: string, action: Record<string, unknown>, extra: Record<string, unknown> = {}) {
    return this.call("state.dispatch", { storeId, action, ...extra });
  }
  /**
   * Lists available fixtures.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  fixtureList() { return this.call("fixture.list", {}); }
  /**
   * Applies fixture data within a scope.
   *
   * @param fixtureId - Fixture identifier.
   * @param data - Fixture payload.
   * @param scope - Capability or fixture scope.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  fixtureApply(fixtureId: string, data: Record<string, unknown> = {}, scope = "session") {
    return this.call("fixture.apply", { fixtureId, data, scope });
  }
  /**
   * Removes an installed fixture.
   *
   * @param fixtureId - Fixture identifier.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  fixtureRemove(fixtureId: string) { return this.call("fixture.remove", { fixtureId }); }
  /**
   * Lists installed mocks, optionally filtered by port.
   *
   * @param portId - Optional port id.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  mockList(portId?: string) { return this.call("mock.list", portId ? { portId } : {}); }
  /**
   * Installs a mock override specification.
   *
   * @param spec - Motion specification.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  mockInstall(spec: Record<string, unknown>) { return this.call("mock.install", spec); }
  /**
   * Removes a mock override by id.
   *
   * @param overrideId - Mock override id.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  mockRemove(overrideId: string) { return this.call("mock.remove", { overrideId }); }
  /**
   * Lists recorded runtime interventions.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  interventionList() { return this.call("intervention.list", {}); }
  /**
   * Rolls back an intervention to an expected revision.
   *
   * @param interventionId - Intervention id.
   * @param expectedRevision - Expected intervention revision.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  interventionRollback(interventionId: string, expectedRevision?: number) {
    return this.call("intervention.rollback", { interventionId, expectedRevision });
  }
  /**
   * Queries application update status.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  appUpdateStatus() { return this.call("app.update.status", {}); }
  /**
   * Triggers an application update reload with parameters.
   *
   * @param params - RPC parameter object.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  appUpdateReload(params: Record<string, unknown> = {}) { return this.call("app.update.reload", params); }
  /**
   * Applies an application module update.
   *
   * @param params - RPC parameter object.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  appUpdateModule(params: Record<string, unknown>) { return this.call("app.update.module", params); }
  /**
   * Evaluates an expression in a paused debugger frame.
   *
   * @param pauseId - Debugger pause id.
   * @param frameIndex - Frame index in the pause.
   * @param expression - Expression to evaluate.
   * @param expectedCodeRevision - Expected code revision digest.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  debugEvalFrame(pauseId: string, frameIndex: number, expression: string, expectedCodeRevision?: string) {
    return this.call("debug.eval_frame", { pauseId, frameIndex, expression, expectedCodeRevision });
  }
  /**
   * Starts a recording session.
   *
   * @param params - RPC parameter object.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  recordStart(params: Record<string, unknown> = {}) { return this.call("record.start", params); }
  /**
   * Stops the active recording session.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  recordStop() { return this.call("record.stop", {}); }
  /**
   * Lists available recordings.
   *
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  recordList() { return this.call("record.list", {}); }
  /**
   * Inspects a recording by id.
   *
   * @param recordingId - Recording identifier.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  recordInspect(recordingId: string) { return this.call("record.inspect", { recordingId }); }
  /**
   * Opens a replay session for a recording.
   *
   * @param recordingId - Recording identifier.
   * @param overrides - Optional replay overrides.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  replayOpen(recordingId: string, overrides?: unknown) { return this.call("replay.open", { recordingId, overrides }); }
  /**
   * Seeks a replay session to a sequence number.
   *
   * @param replayId - Replay session id.
   * @param seq - Replay sequence number.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  replaySeek(replayId: string, seq: number) { return this.call("replay.seek", { replayId, seq }); }
  /**
   * Advances a replay session by one step.
   *
   * @param replayId - Replay session id.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  replayStep(replayId: string) { return this.call("replay.step", { replayId }); }
  /**
   * Inspects replay state with an optional query.
   *
   * @param replayId - Replay session id.
   * @param query - Optional replay query.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  replayInspect(replayId: string, query?: string) { return this.call("replay.inspect", { replayId, query }); }
  /**
   * Requests a replay diff.
   *
   * @param replayId - Replay session id.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  replayDiff(replayId: string) { return this.call("replay.diff", { replayId }); }
  /**
   * Forks a replay session with overrides.
   *
   * @param replayId - Replay session id.
   * @param overrides - Optional replay overrides.
   * @param seekSeq - Method parameter.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  replayFork(replayId: string, overrides: unknown, seekSeq?: number) {
    return this.call("replay.fork", { replayId, overrides, seekSeq });
  }
  /**
   * Closes a replay session.
   *
   * @param replayId - Replay session id.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  replayClose(replayId: string) { return this.call("replay.close", { replayId }); }
  /**
   * Records feature coverage evidence.
   *
   * @param params - RPC parameter object.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  coverageRecord(params: Record<string, unknown>) { return this.call("coverage.record", params); }
  /**
   * Produces a coverage report, optionally for one feature.
   *
   * @param featureId - Optional feature id.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  coverageReport(featureId?: string) { return this.call("coverage.report", featureId ? { featureId } : {}); }
  /**
   * Lists coverage gaps, optionally for one feature.
   *
   * @param featureId - Optional feature id.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  coverageGaps(featureId?: string) { return this.call("coverage.gaps", featureId ? { featureId } : {}); }
  /**
   * Explains coverage for a target.
   *
   * @param target - Coverage target.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  coverageExplain(target: string) { return this.call("coverage.explain", { target }); }

  /**
   * Runs a test transaction through the debug-first protocol.
   *
   * @param opts - Test suite and test names.
   * @param fn - Test body receiving run/attempt/step helpers.
   * @returns The host RPC result envelope.
   * @throws Throws when the HTTP request fails or returns a non-2xx status.
   */
  async runDebugFirstTest(
    opts: { suiteName: string; testName: string },
    fn: (ctx: {
      runId: string;
      attemptId: string;
      step: <T>(name: string, body: () => Promise<T>) => Promise<T>;
    }) => Promise<void>
  ) {
    const startRes = await this.call<{
      run?: { run_id?: string; active_attempt_id?: string };
      attempt?: { attempt_id?: string };
    }>("test.start", { suiteId: opts.suiteName, testName: opts.testName });
    if (!startRes.ok || !startRes.data?.run?.run_id) {
      throw new Error(`test.start failed: ${rpcFailure(startRes, this.token)}`);
    }
    const runId = startRes.data.run.run_id;
    const safeError = (err: unknown) => {
      const message = describeError(err);
      return message.includes(this.token) ? new Error(message.replaceAll(this.token, "[REDACTED]")) : err;
    };
    let failed = false;
    try {
      // test.start creates attempt #1. test.attempt starts a new retry.
      const attemptId = startRes.data.attempt?.attempt_id ?? startRes.data.run.active_attempt_id;
      if (!attemptId) throw new Error("test.start failed: missing active attempt");
      await fn({
        runId,
        attemptId,
        step: async <T>(name: string, body: () => Promise<T>) => {
          try {
            const begin = await this.call<{ step?: { step_id?: string } }>("test.step_begin", {
              runId, attemptId, label: name,
            });
            const stepId = begin.data?.step?.step_id;
            if (!begin.ok || !stepId) {
              throw new Error(`test.step_begin('${name}') failed: ${rpcFailure(begin, this.token)}`);
            }
            let outcome: { passed: true; value: T } | { passed: false; error: unknown };
            try {
              outcome = { passed: true, value: await body() };
            } catch (err) {
              outcome = { passed: false, error: safeError(err) };
            }
            // A lost acknowledgement does not prove the host rejected the first result.
            const end = await this.call("test.step_end", {
              runId, stepId, passed: outcome.passed,
              ...(outcome.passed
                ? { receipt: { stepName: name, completed: true } }
                : { diagnostics: { message: describeError(outcome.error) } }),
            });
            if (!end.ok) {
              const reason = outcome.passed ? "" : ` (${describeError(outcome.error)})`;
              throw new Error(`test.step_end('${name}') failed${reason}: ${rpcFailure(end, this.token)}`);
            }
            if (!outcome.passed) throw outcome.error;
            return outcome.value;
          } catch (err) {
            // A caller may handle a step failure and keep collecting diagnostics.
            failed = true;
            throw safeError(err);
          }
        },
      });
    } catch (err) {
      const failure = safeError(err);
      const finish = await this.call("test.finish", { runId, passed: false });
      if (!finish.ok) {
        throw new Error(
          `test run failed (${describeError(failure)}) and test.finish failed: ${rpcFailure(finish, this.token)}`
        );
      }
      throw failure;
    }
    const finRes = await this.call("test.finish", { runId, passed: !failed });
    if (!finRes.ok) {
      throw new Error(`test.finish failed: ${rpcFailure(finRes, this.token)}`);
    }
    return this.call("test.inspect", { runId });
  }
}
