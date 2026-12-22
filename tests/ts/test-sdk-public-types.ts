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
