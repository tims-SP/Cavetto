#!/usr/bin/env node
/**
 * Generative & Model-Based Property Tests (`fast-check`) for:
 * - `@cavetto/devtools-redux` (`FTR-DEV-008`: redaction, hash determinism, baseQuery fault & replay gating)
 * - `apps/settings-redux/store.js` (`FTR-TST-007`: async response-order race model checking & minimal counterexample capture)
 */
import assert from "node:assert/strict";
import fc from "fast-check";
import {
  computeStateHash,
  createCavettoBaseQuery,
  redactValue,
} from "../../packages/cavetto-devtools-redux/index.js";
import {
  createSettingsReduxApp,
  resetAll,
  saveFailed,
  saveRequested,
  saveSucceeded,
  searchResolved,
  searchStarted,
  setEndpoint,
  setEnv,
  setRaceMode,
  setRetries,
  toggleTheme,
} from "../../apps/settings-redux/store.js";

function testRedactionAndHashing() {
  fc.assert(
    fc.property(
      fc.record({
        apiToken: fc.string({ minLength: 4, maxLength: 32 }),
        secretKey: fc.string({ minLength: 4, maxLength: 32 }),
        retries: fc.integer({ min: 0, max: 20 }),
        env: fc.constantFrom("staging", "canary", "production"),
        nested: fc.record({
          password: fc.string({ minLength: 1, maxLength: 20 }),
          label: fc.string({ minLength: 0, maxLength: 40 }),
        }),
      }),
      (payload) => {
        const redacted = redactValue(payload, ["secretKey"]) as Record<string, unknown> & { nested: { password?: unknown } };
        assert.equal(redacted.apiToken, "[REDACTED]");
        assert.equal(redacted.secretKey, "[REDACTED]");
        assert.equal(redacted.nested.password, "[REDACTED]");
        assert.equal(redacted.retries, payload.retries);
        assert.equal(redacted.env, payload.env);

        const h1 = computeStateHash(payload);
        const h2 = computeStateHash({ ...payload, apiToken: "totally-different-secret" });
        assert.equal(h1, h2, "stateHash must be invariant to redacted secret changes");
      }
    ),
    { numRuns: 100, seed: 4242 }
  );
}

async function testBaseQueryFaultAndReplayIsolation() {
  const bq = createCavettoBaseQuery({
    baseUrl: "https://gateway.local",
    portId: "settings.api",
  });

  // Live normal request succeeds
  globalThis.__cavettoReplayMode = undefined;
  globalThis.__cavettoInstallHostOverride?.({
    override_id: "ov-ok",
    port_id: "settings.api",
    behavior: { response: { saved: true, source: "fake" } },
  });
  const okRes = await bq({ url: "/prefs", method: "POST" });
  assert.deepEqual(okRes.data, { saved: true, source: "fake" });

  // Fault injection via host override
  globalThis.__cavettoInstallHostOverride?.({
    override_id: "ov-ok",
    port_id: "settings.api",
    behavior: { fault: true, status: 503, message: "Injected 503" },
  });
  const faultRes = await bq({ url: "/prefs", method: "POST" });
  assert.equal((faultRes.error as { status?: unknown } | undefined)?.status, 503);

  globalThis.__cavettoRemoveHostOverride?.("ov-ok");

  // Replay mode strictly blocks unstubbed network egress
  globalThis.__cavettoReplayMode = true;
  try {
    const blockedRes = await bq({ url: "/prefs", method: "POST" });
    const blockedError = blockedRes.error as { status?: unknown; error?: unknown } | undefined;
    assert.equal(blockedError?.status, 499);
    assert.match(String(blockedError?.error), /REPLAY_NETWORK_BLOCKED/);
  } finally {
    globalThis.__cavettoReplayMode = undefined;
  }
}

function testGuardedStateMachineModel() {
  fc.assert(
    fc.property(
      fc.array(
        fc.oneof(
          fc.record({ kind: fc.constant("toggleTheme") }),
          fc.record({ kind: fc.constant("setEnv"), env: fc.constantFrom("staging", "canary", "production") }),
          fc.record({ kind: fc.constant("setRetries"), retries: fc.integer({ min: 0, max: 10 }) }),
          fc.record({ kind: fc.constant("setEndpoint"), url: fc.constantFrom("https://a.test/v1", "https://b.test/v2") }),
          fc.record({ kind: fc.constant("searchStart"), query: fc.string({ minLength: 1, maxLength: 12 }) }),
          fc.record({ kind: fc.constant("searchResolve"), seqOffset: fc.integer({ min: 0, max: 3 }), tag: fc.string({ minLength: 1, maxLength: 8 }) }),
          fc.record({ kind: fc.constant("saveFlow"), succeed: fc.boolean() }),
          fc.record({ kind: fc.constant("reset") })
        ),
        { minLength: 1, maxLength: 40 }
      ),
      (cmds) => {
        const app = createSettingsReduxApp({ storeId: "modelStore" });
        app.store.dispatch(setRaceMode("guarded"));

        let modelTheme = "dark";
        let modelEnv = "staging";
        let modelRetries = 1;
        let modelLatestSeq = 0;
        let modelWinnerSeq = 0;

        for (const cmd of cmds) {
          switch (cmd.kind) {
            case "toggleTheme":
              app.store.dispatch(toggleTheme());
              modelTheme = modelTheme === "dark" ? "light" : "dark";
              break;
            case "setEnv":
              app.store.dispatch(setEnv(cmd.env));
              modelEnv = cmd.env;
              break;
            case "setRetries":
              app.store.dispatch(setRetries(cmd.retries));
              modelRetries = cmd.retries;
              break;
            case "setEndpoint":
              app.store.dispatch(setEndpoint(cmd.url));
              break;
            case "searchStart":
              app.store.dispatch(searchStarted({ query: cmd.query }));
              modelLatestSeq += 1;
              break;
            case "searchResolve": {
              const targetSeq = Math.max(1, modelLatestSeq - cmd.seqOffset);
              app.store.dispatch(
                searchResolved({ requestSeq: targetSeq, items: [`item:${targetSeq}:${cmd.tag}`] })
              );
              if (targetSeq >= modelLatestSeq) {
                modelWinnerSeq = targetSeq;
              }
              break;
            }
            case "saveFlow":
              app.store.dispatch(saveRequested());
              if (cmd.succeed) app.store.dispatch(saveSucceeded());
              else app.store.dispatch(saveFailed("simulated"));
              break;
            case "reset":
              app.store.dispatch(resetAll());
              app.store.dispatch(setRaceMode("guarded"));
              modelTheme = "dark";
              modelEnv = "staging";
              modelRetries = 1;
              modelLatestSeq = 0;
              modelWinnerSeq = 0;
              break;
          }

          const s = app.store.getState().settings;
          assert.equal(s.theme, modelTheme);
          assert.equal(s.env, modelEnv);
          assert.equal(s.retries, modelRetries);
          assert.equal(s.latestRequestSeq, modelLatestSeq);
          assert.equal(s.raceWinnerSeq, modelWinnerSeq);
          // Monotonic guard invariant: guarded store NEVER lets winnerSeq lag when stale resolve arrived after newer start
          if (modelLatestSeq > 0 && s.raceWinnerSeq > 0) {
            assert.ok(s.raceWinnerSeq >= modelWinnerSeq);
          }
        }
        app.unregisterStore();
      }
    ),
    { numRuns: 150, seed: 2026 }
  );
}

function testCounterexampleCaptureInRacyMode() {
  // Explicitly verify fast-check catches stale out-of-order response overwriting newer query in "racy" mode!
  let capturedCounterexample: unknown = null;
  try {
    fc.assert(
      fc.property(
        fc.array(
          fc.constantFrom("start_A", "start_B", "resolve_1", "resolve_2"),
          { minLength: 4, maxLength: 12 }
        ),
        (ops) => {
          const app = createSettingsReduxApp({ storeId: "racyStore" });
          app.store.dispatch(setRaceMode("racy"));
          for (const op of ops) {
            if (op === "start_A") app.store.dispatch(searchStarted({ query: "qA" }));
            else if (op === "start_B") app.store.dispatch(searchStarted({ query: "qB" }));
            else if (op === "resolve_1") app.store.dispatch(searchResolved({ requestSeq: 1, items: ["stale:1"] }));
            else if (op === "resolve_2") app.store.dispatch(searchResolved({ requestSeq: 2, items: ["fresh:2"] }));
            const s = app.store.getState().settings;
            if (s.latestRequestSeq >= 2 && s.raceWinnerSeq > 0 && s.raceWinnerSeq < s.latestRequestSeq) {
              throw new Error(`STALE_RACE_OVERWRITE: winnerSeq=${s.raceWinnerSeq} < latestSeq=${s.latestRequestSeq}`);
            }
          }
          app.unregisterStore();
        }
      ),
      { numRuns: 200, seed: 777 }
    );
  } catch (err: unknown) {
    const cause = err instanceof Error && "cause" in err ? (err as { cause?: unknown }).cause : undefined;
    capturedCounterexample = `${String(err)}\n${String(cause || "")}`;
  }
  assert.ok(
    capturedCounterexample && String(capturedCounterexample).includes("STALE_RACE_OVERWRITE"),
    "fast-check must detect stale async overwrite counterexample in racy mode"
  );
}

async function main() {
  testRedactionAndHashing();
  await testBaseQueryFaultAndReplayIsolation();
  testGuardedStateMachineModel();
  testCounterexampleCaptureInRacyMode();
  console.log(
    JSON.stringify({
      ok: true,
      suite: "redux-fast-check-properties",
      checks: [
        "redaction_and_hash_invariance",
        "baseQuery_fault_and_replay_isolation",
        "guarded_rtk_state_machine_model",
        "racy_async_counterexample_detection",
      ],
    })
  );
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
