export type LeaseRole = "observer" | "controller" | "owner";

export interface RuntimeResponse<T = any> {
  ok: boolean;
  summary?: string;
  data?: T;
  diagnostics?: any[];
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
  lifecycle_policy: "reset_fixture" | "preserve";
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
  token: string;
  principalId: string;
  leaseEpoch: number | null;
  allowSelfSignedLoopback: boolean;

  constructor(opts?: {
    endpoint?: string;
    token?: string;
    principalId?: string;
    allowSelfSignedLoopback?: boolean;
  });

  call<T = any>(method: string, params?: Record<string, unknown>): Promise<RuntimeResponse<T>>;
  callTimed<T = any>(method: string, params?: Record<string, unknown>): Promise<{ response: RuntimeResponse<T>; rttUs: number }>;
  acquireController(ttlSecs?: number, role?: LeaseRole): Promise<number>;
  status(): Promise<RuntimeResponse>;
  appStatus(): Promise<RuntimeResponse>;
  observe(): Promise<RuntimeResponse>;
  query(criteria: Record<string, unknown>): Promise<RuntimeResponse>;
  act(targetId: string, action?: string, value?: unknown): Promise<RuntimeResponse>;
  actTimed(targetId: string, action?: string, value?: unknown): Promise<{ response: RuntimeResponse; rttUs: number }>;
  waitForId(targetId: string, timeoutMs?: number, pollMs?: number): Promise<RuntimeResponse>;
  reloadApp(): Promise<RuntimeResponse>;
  trace(filter?: Record<string, unknown>): Promise<RuntimeResponse>;
  runScenario(scenario: ScenarioSpec): Promise<RuntimeResponse>;
  capture(): Promise<RuntimeResponse>;
  readArtifact(relativeKey: string): Promise<RuntimeResponse>;
  capList(): Promise<RuntimeResponse>;
  capInvoke(capabilityId: string, action?: string, args?: Record<string, unknown>): Promise<RuntimeResponse>;
  inspectCatalog(): Promise<RuntimeResponse>;
  inspectExpand(handleId: string): Promise<RuntimeResponse>;
  grantCapability(capabilityId: string, scope?: Record<string, unknown>): Promise<RuntimeResponse>;
  runMatchedBenchmark(steps?: number): Promise<RuntimeResponse<MatchedBenchResult>>;
}
