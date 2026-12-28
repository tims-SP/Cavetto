export type LeaseRole = "observer" | "controller" | "owner";

/** Read-only cursor; sequence remains decimal text for the full u64 watermark. */
export interface MotionWatchCursor {
  generationId: string;
  sequence: string;
  trackId: string | null;
  stateDigest: string;
}

export interface MotionCompareOptions {
  trackId?: string;
}

export interface MotionWatchOptions {
  trackId?: string;
  after?: MotionWatchCursor;
  limit?: number;
}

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

export declare function computeLatencyStats(samplesUs: number[]): LatencyStats;

export declare class CavettoTestSdkClient {
  endpoint: string;
  /** Active credential. Do not log it or store it in test artifacts. */
  token: string;
  principalId: string;
  leaseEpoch: number | null;
  allowSelfSignedLoopback: boolean;

  /** Uses CAVETTO_DEV_RUNTIME_TOKEN when token is omitted. Throws if neither supplies a credential. */
  constructor(opts?: {
    endpoint?: string;
    token?: string;
    principalId?: string;
    allowSelfSignedLoopback?: boolean;
  });

  call<T = unknown>(method: string, params?: Record<string, unknown>): Promise<RuntimeResponse<T>>;
  callTimed<T = unknown>(method: string, params?: Record<string, unknown>): Promise<{ response: RuntimeResponse<T>; rttUs: number }>;
  acquireController(ttlSecs?: number, role?: LeaseRole): Promise<number>;
  status(): Promise<RuntimeResponse>;
  appStatus(): Promise<RuntimeResponse>;
  observe(opts?: Record<string, unknown>): Promise<RuntimeResponse>;
  diff(opts?: Record<string, unknown>): Promise<RuntimeResponse>;
  query(criteria: Record<string, unknown>): Promise<RuntimeResponse>;
  act(targetId: string, action?: string, value?: unknown): Promise<RuntimeResponse<HostInputResult>>;
  actTimed(targetId: string, action?: string, value?: unknown): Promise<{ response: RuntimeResponse<HostInputResult>; rttUs: number }>;
  actAt(point: [number, number], action?: string, value?: unknown): Promise<RuntimeResponse<HostInputResult>>;
  invoke(targetId: string, action?: string, value?: unknown): Promise<RuntimeResponse>;
  waitFor(cond: Record<string, unknown>): Promise<RuntimeResponse>;
  waitForId(targetId: string, timeoutMs?: number, state?: string): Promise<RuntimeResponse>;
  reloadApp(): Promise<RuntimeResponse>;
  trace(filter?: Record<string, unknown>): Promise<RuntimeResponse>;
  traceHostInput(input: HostInputResult): Promise<HostInputDispatch>;
  runScenario(scenario: ScenarioSpec, options?: ScenarioRunOptions): Promise<RuntimeResponse>;
  capture(): Promise<RuntimeResponse>;
  readArtifact(relativeKey: string): Promise<RuntimeResponse>;
  capList(): Promise<RuntimeResponse>;
  capInvoke(capabilityId: string, action?: string, args?: Record<string, unknown>): Promise<RuntimeResponse>;
  inspectCatalog(): Promise<RuntimeResponse>;
  /** Expand a current-generation handle; defaults offset=0, limit=50 (Runtime clamps limit to 1..100). */
  inspectExpand(handleId: string, page?: { offset?: number; limit?: number }): Promise<RuntimeResponse>;
  grantCapability(capabilityId: string, scope?: Record<string, unknown>): Promise<RuntimeResponse>;
  runMatchedBenchmark(steps?: number): Promise<RuntimeResponse<MatchedBenchResult>>;
  clockSetMode(mode?: string): Promise<RuntimeResponse>;
  clockReset(startUs?: number, mode?: string): Promise<RuntimeResponse>;
  clockAdvance(deltaMs?: number): Promise<RuntimeResponse>;
  clockStepFrame(dtMs?: number | null): Promise<RuntimeResponse>;
  motionWatch(options?: MotionWatchOptions): Promise<RuntimeResponse>;
  motionSnapshot(filter?: Record<string, unknown>): Promise<RuntimeResponse>;
  motionCompare(baseline: RuntimeResponse | Record<string, unknown>, options?: MotionCompareOptions): Promise<RuntimeResponse>;
  motionGraph(): Promise<RuntimeResponse>;
  motionTrace(limit?: number): Promise<RuntimeResponse>;
  motionEvaluate(spec: Record<string, unknown>): Promise<RuntimeResponse>;
  motionReport(spec: Record<string, unknown>): Promise<RuntimeResponse>;
  uiTrajectory(steps: unknown[]): Promise<RuntimeResponse>;
  renderStats(): Promise<RuntimeResponse>;
  sessionCapabilities(): Promise<RuntimeResponse>;
  stateList(): Promise<RuntimeResponse>;
  stateRead(providerId: string): Promise<RuntimeResponse>;
  stateEdit(params: Record<string, unknown>): Promise<RuntimeResponse>;
  stateDispatch(storeId: string, action: Record<string, unknown>, extra?: Record<string, unknown>): Promise<RuntimeResponse>;
  fixtureList(): Promise<RuntimeResponse>;
  fixtureApply(fixtureId: string, data?: Record<string, unknown>, scope?: string): Promise<RuntimeResponse>;
  fixtureRemove(fixtureId: string): Promise<RuntimeResponse>;
  mockList(portId?: string): Promise<RuntimeResponse>;
  mockInstall(spec: Record<string, unknown>): Promise<RuntimeResponse>;
  mockRemove(overrideId: string): Promise<RuntimeResponse>;
  interventionList(): Promise<RuntimeResponse>;
  interventionRollback(interventionId: string, expectedRevision?: number): Promise<RuntimeResponse>;
  appUpdateStatus(): Promise<RuntimeResponse>;
  appUpdateReload(params?: Record<string, unknown>): Promise<RuntimeResponse>;
  appUpdateModule(params: Record<string, unknown>): Promise<RuntimeResponse>;
  debugEvalFrame(pauseId: string, frameIndex: number, expression: string, expectedCodeRevision?: string): Promise<RuntimeResponse>;
  recordStart(params?: Record<string, unknown>): Promise<RuntimeResponse>;
  recordStop(): Promise<RuntimeResponse>;
  recordList(): Promise<RuntimeResponse>;
  recordInspect(recordingId: string): Promise<RuntimeResponse>;
  replayOpen(recordingId: string, overrides?: unknown): Promise<RuntimeResponse>;
  replaySeek(replayId: string, seq: number): Promise<RuntimeResponse>;
  replayStep(replayId: string): Promise<RuntimeResponse>;
  replayInspect(replayId: string, query?: string): Promise<RuntimeResponse>;
  replayDiff(replayId: string): Promise<RuntimeResponse>;
  replayFork(replayId: string, overrides: unknown, seekSeq?: number): Promise<RuntimeResponse>;
  replayClose(replayId: string): Promise<RuntimeResponse>;
  coverageRecord(params: Record<string, unknown>): Promise<RuntimeResponse>;
  coverageReport(featureId?: string): Promise<RuntimeResponse>;
  coverageGaps(featureId?: string): Promise<RuntimeResponse>;
  coverageExplain(target: string): Promise<RuntimeResponse>;
  runDebugFirstTest(
    opts: { suiteName: string; testName: string },
    fn: (ctx: {
      runId: string;
      attemptId: string;
      step: <T>(name: string, body: () => Promise<T>) => Promise<T>;
    }) => Promise<void>
  ): Promise<RuntimeResponse>;
}
