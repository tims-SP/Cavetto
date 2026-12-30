// Public consumers resolve package.json "types", while many in-tree tests import src.
// Both views must admit the same methods and signatures.
import type { CavettoTestSdkClient as Public } from "@cavetto/test-sdk";
import type { CavettoTestSdkClient as Source } from "../../packages/cavetto-test-sdk/src/index.ts";

type CheckClient<Expected, Actual extends Expected> = Actual;
export type DeclaredClient = CheckClient<Source, Public>;
export type ImplementedClient = CheckClient<Public, Source>;

// Package exports and direct shipped-module consumers must expose cursor types.
import type { MotionWatchCursor, MotionWatchOptions, RuntimeResponse } from "@cavetto/test-sdk";
import type {
  MotionWatchCursor as ShippedCursor,
  MotionWatchOptions as ShippedOptions,
} from "../../packages/cavetto-test-sdk/index.mjs";
import type {
  MotionWatchCursor as SourceCursor,
  MotionWatchOptions as SourceOptions,
} from "../../packages/cavetto-test-sdk/src/index.ts";

export type DeclaredMotionCursor = CheckClient<SourceCursor, MotionWatchCursor>;
export type ImplementedMotionCursor = CheckClient<MotionWatchCursor, SourceCursor>;
export type ShippedMotionCursor = CheckClient<MotionWatchCursor, ShippedCursor>;
export type DeclaredMotionOptions = CheckClient<SourceOptions, MotionWatchOptions>;
export type ImplementedMotionOptions = CheckClient<MotionWatchOptions, SourceOptions>;
export type ShippedMotionOptions = CheckClient<MotionWatchOptions, ShippedOptions>;

function checkPublicMotionWatch(client: Public) {
  const cursor: MotionWatchCursor = {
    generationId: "generation-1", sequence: "18446744073709551615",
    trackId: null, stateDigest: "digest-1",
  };
  const options: MotionWatchOptions = { trackId: "track-1", after: cursor, limit: 2 };
  const initial: Promise<RuntimeResponse> = client.motionWatch();
  const next: Promise<RuntimeResponse> = client.motionWatch(options);
  // @ts-expect-error A numeric watermark would lose the full u64 cursor value.
  client.motionWatch({ after: { ...cursor, sequence: 9007199254740992 } });
  // @ts-expect-error The public page size is numeric, not an untyped RPC object.
  client.motionWatch({ limit: "2" });
  return [initial, next];
}

// Compare has a selected-track option, without exposing an unrelated explicit current snapshot.
import type { MotionCompareOptions } from "@cavetto/test-sdk";
import type { MotionCompareOptions as ShippedCompareOptions } from "../../packages/cavetto-test-sdk/index.mjs";
import type { MotionCompareOptions as SourceCompareOptions } from "../../packages/cavetto-test-sdk/src/index.ts";
export type DeclaredCompareOptions = CheckClient<SourceCompareOptions, MotionCompareOptions>;
export type ImplementedCompareOptions = CheckClient<MotionCompareOptions, SourceCompareOptions>;
export type ShippedMotionCompareOptions = CheckClient<MotionCompareOptions, ShippedCompareOptions>;
function checkPublicMotionCompare(client: Public) {
  const baseline = { ok: true, data: { tracks: [] } };
  const all: Promise<RuntimeResponse> = client.motionCompare(baseline);
  const selected: Promise<RuntimeResponse> = client.motionCompare(baseline, { trackId: "a" });
  // @ts-expect-error A selected track identity must be a string.
  client.motionCompare(baseline, { trackId: 1 });
  // @ts-expect-error Explicit current is not part of the public compare helper.
  client.motionCompare(baseline, { current: { tracks: [] } });
  return [all, selected];
}

async function checkOriginalMotionSnapshotResponse(client: Public) {
  const baseline = await client.motionSnapshot({ trackId: "a" });
  const result: Promise<RuntimeResponse> = client.motionCompare(baseline, { trackId: "a" });
  return result;
}

// The supervised replay driver uses the same public helper as a single-session run.
import type { ScenarioRunOptions, ScenarioSpec, ScenarioStep } from "@cavetto/test-sdk";
import type { ScenarioRunOptions as SourceRunOptions, ScenarioStep as SourceStep } from "../../packages/cavetto-test-sdk/src/index.ts";
import type { ScenarioRunOptions as ShippedRunOptions, ScenarioStep as ShippedStep } from "../../packages/cavetto-test-sdk/index.mjs";
export type DeclaredRunOptions = CheckClient<SourceRunOptions, ScenarioRunOptions>;
export type ImplementedRunOptions = CheckClient<ScenarioRunOptions, SourceRunOptions>;
export type ShippedRunOptionsCheck = CheckClient<ScenarioRunOptions, ShippedRunOptions>;
export type DeclaredStep = CheckClient<SourceStep, ScenarioStep>;
export type ImplementedStep = CheckClient<ScenarioStep, SourceStep>;
export type ShippedStepCheck = CheckClient<ScenarioStep, ShippedStep>;

function checkPublicScenario(client: Public, scenario: ScenarioSpec) {
  const steps: ScenarioStep[] = [
    { action: "navigate", target_id: "main-tabs-data" },
    { action: "double_click", target_id: "card", anchor: "top_left", offset: [2, 1], route: "host_input" },
    { action: "pointer_down", point: [5, 7] }, { action: "pointer_move" }, { action: "pointer_up" },
    { action: "key_down" }, { action: "scroll", value: [0, 20] },
    { action: "clock_mode" }, { action: "clock_advance", value: 16 }, { action: "clock_step" },
    { action: "trajectory", value: [] }, { action: "click", target_id: "save", route: "framework_invoke" },
  ];
  const restartFrom = { pid: 12, sessionId: "old-session", processInstanceId: "old-process" };
  const run = { ...scenario, steps, lifecycle_policy: "restart_app" } satisfies ScenarioSpec;
  const initial: Promise<RuntimeResponse> = client.runScenario(scenario);
  const restarted: Promise<RuntimeResponse> = client.runScenario(run, { restartFrom });
  client.runScenario(run, { restartFrom: { ...restartFrom, leaseEpoch: 1 } });
  // @ts-expect-error A restart identity requires the previous process instance.
  client.runScenario(run, { restartFrom: { pid: 12, sessionId: "old-session" } });
  // @ts-expect-error The recorded lease epoch must be numeric.
  client.runScenario(run, { restartFrom: { ...restartFrom, leaseEpoch: "1" } });
  // @ts-expect-error Only actions dispatched by the scenario runtime are public.
  steps.push({ action: "key_up" });
  // @ts-expect-error The route must be an explicit supported dispatch path.
  steps.push({ action: "click", route: "native" });
  // @ts-expect-error The wire anchor uses snake_case.
  steps.push({ action: "click", anchor: "topLeft" });
  // @ts-expect-error The offset must contain exactly two coordinates.
  steps.push({ action: "click", offset: [1] });
  return [initial, restarted];
}
