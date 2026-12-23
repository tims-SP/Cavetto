#!/usr/bin/env node
/**
 * Debug-First Live Development, Runtime Intervention, HMR/Update, Recording & Fresh-VM Replay E2E
 * driving a live `settings-redux` host (native `cavetto-dev-host` or Web `cavetto-web-bridge`)
 * via `CavettoTestSdkClient`.
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import { CavettoTestSdkClient } from "../../packages/cavetto-test-sdk/src/index.ts";

function getArg(argv: string[], flag: string, fallback: string | null = null): string | null {
  const idx = argv.indexOf(flag);
  if (idx >= 0 && idx + 1 < argv.length) return argv[idx + 1] ?? fallback;
  return fallback;
}

async function main() {
  const argv = process.argv.slice(2);
  const endpoint = getArg(argv, "--endpoint");
  if (!endpoint) {
    throw new Error("Usage: run-ts.mjs tests/ts/run-live-intervention-and-replay-e2e.ts --endpoint <url> [--token <tok>] [--principal <id>] [--bundle <path>] [--out <path>]");
  }
  const principal = getArg(argv, "--principal");
  if (argv.includes("--principal") && (!principal || principal.startsWith("--"))) {
    throw new Error("Missing --principal value");
  }
  const token = getArg(argv, "--token");
  if (argv.includes("--token") && (!token || token.startsWith("--"))) {
    throw new Error("Missing --token value. Prefer CAVETTO_DEV_RUNTIME_TOKEN");
  }
  const bundlePath = getArg(argv, "--bundle", "dist/settings-redux.debug.js")!;
  const outPath = getArg(argv, "--out");

  const client = new CavettoTestSdkClient({
    endpoint,
    ...(token === null ? {} : { token }),
    principalId: principal ?? "live-e2e-sdk",
    allowSelfSignedLoopback: true,
  });
  await client.acquireController(600, "controller");

  let recordingId = "";
  let replayId = "";
  let forkReplayId = "";
  let hmrStatus = "";
  let nativeInput = false;

  const report = await client.runDebugFirstTest(
    { suiteName: "pr20-pr21-live-e2e", testName: "settings-redux-intervention-hmr-replay" },
    async ({ runId, step }) => {
      await step("l0_capabilities", async () => {
        const caps = await client.sessionCapabilities();
        assert.equal(caps.ok, true);
        const inventory = caps.data as { capabilities?: unknown; execution_mode?: string } | undefined;
        assert.ok(Array.isArray(inventory?.capabilities));
        nativeInput = inventory?.execution_mode === "native-window";
      });

      await step("l2_provider_sync_edit_and_rollback", async () => {
        // Ensure Debug Provider mirrors live JS runtime registration or register/sync
        const stateList = await client.stateList();
        assert.equal(stateList.ok, true);
        const reg = await client.call("state.register_provider", {
          providerId: "settings.redux.runtime",
          ownerKind: "application_provider",
          fields: [
            { field_name: "endpoint", field_type: "string", writable: true, redacted: false },
            { field_name: "env", field_type: "string", writable: true, redacted: false },
            { field_name: "retries", field_type: "number", writable: true, redacted: false },
            { field_name: "apiToken", field_type: "string", writable: false, redacted: true },
          ],
          values: {
            endpoint: "https://api.example.com/v1/settings",
            env: "staging",
            retries: 1,
            apiToken: "sk-live-secret-token-9988",
          },
        });
        assert.equal(reg.ok, true);

        const rd = await client.stateRead("settings.redux.runtime");
        assert.equal(rd.ok, true);
        assert.equal((rd.data as { values?: { apiToken?: unknown } } | undefined)?.values?.apiToken, "[REDACTED]");

        const ed = await client.stateEdit({
          providerId: "settings.redux.runtime",
          field: "retries",
          value: 4,
          expectedRevision: (rd.data as { revision?: number } | undefined)?.revision,
          reason: "E2E retry budget adjustment",
        });
        assert.equal(ed.ok, true);
        assert.equal((ed.data as { intervention?: { readback_value?: unknown } } | undefined)?.intervention?.readback_value, 4);

        const ivId = (ed.data as { intervention?: { intervention_id?: string } } | undefined)?.intervention?.intervention_id as string;
        const rb = await client.interventionRollback(ivId);
        assert.equal(rb.ok, true);
        const rdAfter = await client.stateRead("settings.redux.runtime");
        assert.equal((rdAfter.data as { values?: { retries?: unknown } } | undefined)?.values?.retries, 1);
      });

      await step("l2_store_dispatch_action", async () => {
        const disp = await client.stateDispatch("settingsStore", {
          type: "settings/setEnv",
          payload: "canary",
        });
        assert.equal(disp.ok, true, `state.dispatch failed: ${JSON.stringify(disp)}`);
        assert.equal((disp.data as { readback?: { state?: { settings?: { env?: unknown } } } } | undefined)?.readback?.state?.settings?.env, "canary");
      });

      await step("l3_storage_fault_override_save_and_retry", async () => {
        const mInst = await client.mockInstall({
          override_id: "ov-settings-storage-fault",
          port_id: "settings.storage",
          provider_id: "storage.fake",
          provider_kind: "stub",
          spied: true,
          scope: "session",
          fault: {
            profile_id: "eio-fault",
            delay_ms: 0,
            remaining_failures: 1,
            error_code: "EIO",
            error_message: "Injected storage EIO via Live Intervention",
          },
          call_count: 0,
          reason: "verify settings fault/retry UX under storage fault",
        });
        assert.equal(mInst.ok, true, `mock.install failed: ${JSON.stringify(mInst)}`);
        const removeStorage = async () => {
          const result = await client.mockRemove("ov-settings-storage-fault");
          assert.equal(result.ok, true, `mock.remove failed: ${JSON.stringify(result)}`);
        };

        if (nativeInput) {
          const api = await client.mockInstall({
            override_id: "ov-settings-api-stub",
            port_id: "settings.api",
            provider_id: "api.fake",
            provider_kind: "stub",
            scope: "session",
            stub_response: { ok: true },
          });
          assert.equal(api.ok, true, `mock.install failed: ${JSON.stringify(api)}`);
        }

        const clickSave = await client.act("save-btn", "click");
        assert.equal(clickSave.ok, true, `act(save-btn) failed: ${JSON.stringify(clickSave)}`);
        await client.waitForId("fault-alert", 6000);
        if (!nativeInput) await removeStorage();

        const clickRetry = await client.act("retry-save-btn", "click");
        assert.equal(clickRetry.ok, true, `act(retry-save-btn) failed: ${JSON.stringify(clickRetry)}`);
        await client.waitForId("saved-toast", 6000);

        if (nativeInput) {
          for (const [click, expectedStatus] of [[clickSave, "error"], [clickRetry, "ok"]] as const) {
            const receipt = click.data?.receipt;
            assert.ok(receipt);
            const trace = await client.trace({ operationId: receipt.operation_id, afterSeq: 0 });
            assert.equal(trace.ok, true);
            const evidence = trace.data as {
              spans: { span_kind: string; name: string; status: string; trace_id: string; parent_span_id: string }[];
            };
            const hits = evidence.spans.filter((span) =>
              span.span_kind === "dependency_call" && span.name === "settings.storage"
            );
            assert.equal(hits.length, 1);
            const [hit] = hits;
            assert.ok(hit, "Missing settings.storage dependency span");
            assert.equal(hit.trace_id, receipt.trace_id);
            assert.equal(hit.parent_span_id, receipt.span_id);
            assert.equal(hit.status, expectedStatus);
          }
          await removeStorage();
          const api = await client.mockRemove("ov-settings-api-stub");
          assert.equal(api.ok, true, `mock.remove failed: ${JSON.stringify(api)}`);
        }
      });

      await step("u3_eval_source_module_hmr", async () => {
        const hmr = await client.appUpdateModule({
          moduleId: "apps/settings-redux/App.tsx",
          codeRevision: "rev-e2e-hmr-1",
          artifactDigest: "sha256:e2e-hmr-1",
          hmrAccepted: true,
          source:
            "JSON.stringify(globalThis.__cavettoHmrApply('apps/settings-redux/App.tsx', 'rev-e2e-hmr-1'));",
        });
        assert.equal(hmr.ok, true, `app.update.module failed: ${JSON.stringify(hmr)}`);
        hmrStatus = (hmr.data as { receipt?: { status?: string } } | undefined)?.receipt?.status ?? "";
        assert.equal(hmrStatus, "committed", `unexpected hmr receipt: ${JSON.stringify(hmr)}`);
        assert.equal((hmr.data as { receipt?: { details?: { hmr_result?: { preserved?: unknown } } } } | undefined)?.receipt?.details?.hmr_result?.preserved, true);
        await client.waitForId("settings-redux-root", 4000);
      });

      await step("r0_r5_recording_and_fresh_vm_replay", async () => {
        const bundleB64 = fs.existsSync(bundlePath)
          ? fs.readFileSync(bundlePath).toString("base64")
          : undefined;
        const recStart = await client.recordStart({
          appId: "settings-redux",
          bundleBase64: bundleB64,
        });
        assert.equal(recStart.ok, true, `record.start failed: ${JSON.stringify(recStart)}`);
        recordingId = (recStart.data as { recording: { recording_id: string } }).recording.recording_id;

        const d1 = await client.stateDispatch("settingsStore", {
          type: "settings/toggleTheme",
        });
        assert.equal(d1.ok, true, `toggleTheme dispatch failed: ${JSON.stringify(d1)}`);

        await client.waitForId("trigger-race-btn", 6000);
        const act1 = await client.act("trigger-race-btn", "click");
        assert.equal(act1.ok, true, `trigger-race-btn failed: ${JSON.stringify(act1)}`);

        assert.ok(act1.data);
        const dispatch = await client.traceHostInput(act1.data);
        assert.equal(dispatch.backend, "rune");
        assert.equal(dispatch.targetId, "trigger-race-btn");
        const recStop = await client.recordStop();
        assert.equal(recStop.ok, true, `record.stop failed: ${JSON.stringify(recStop)}`);

        const recInsp = await client.recordInspect(recordingId);
        assert.equal(recInsp.ok, true, `record.inspect failed: ${JSON.stringify(recInsp)}`);
        assert.equal((recInsp.data as { recording?: { format_version?: number } })?.recording?.format_version, 2);
        assert.ok(((recInsp.data as { entries?: unknown[] } | undefined)?.entries?.length ?? 0) >= 2);

        const repOpen = await client.replayOpen(recordingId);
        assert.equal(repOpen.ok, true, `replay.open failed: ${JSON.stringify(repOpen)}`);
        replayId = (repOpen.data as { replay: { replay_id: string } }).replay.replay_id;

        const repSeekEnd = await client.replaySeek(replayId, (recInsp.data as { entries?: unknown[] } | undefined)?.entries?.length ?? 0);
        assert.equal(repSeekEnd.ok, true, `replay.seek end failed: ${JSON.stringify(repSeekEnd)}`);

        // Rewind cursor back to seq 1
        const repRewind = await client.replaySeek(replayId, 1);
        assert.equal(repRewind.ok, true, `replay.seek rewind failed: ${JSON.stringify(repRewind)}`);
        assert.equal((repRewind.data as { replay?: { current_seq?: unknown } } | undefined)?.replay?.current_seq, 1);

        // Fork immutable What-If replay branch
        const forked = await client.replayFork(replayId, { raceMode: "guarded", retries: 5 }, 2);
        assert.equal(forked.ok, true, `replay.fork failed: ${JSON.stringify(forked)}`);
        forkReplayId = (forked.data as { replay: { replay_id: string } }).replay.replay_id;
        assert.notEqual(forkReplayId, replayId);

        const diff = await client.replayDiff(replayId);
        assert.equal(diff.ok, true, `replay.diff failed: ${JSON.stringify(diff)}`);

        await client.replayClose(replayId);
        await client.replayClose(forkReplayId);
      });

      await step("c0_coverage_record_and_explain", async () => {
        const covOk = await client.coverageRecord({
          featureId: "FTR-DEV-008",
          behaviorId: "settings-redux.save-retry-and-hmr",
          dimension: "e2e_live_host",
          targetProfile: "spidermonkey",
          state: "evidenced",
          runRef: `test://${runId}`,
          evidenceRefs: [`rec://${recordingId}`, `test://${runId}`],
          metadata: { hmrStatus },
        });
        assert.equal(covOk.ok, true, `coverage.record failed: ${JSON.stringify(covOk)}`);
        assert.equal((covOk.data as { coverage?: { state?: unknown } } | undefined)?.coverage?.state, "evidenced");

        const rep = await client.coverageReport("FTR-DEV-008");
        assert.equal(rep.ok, true, `coverage.report failed: ${JSON.stringify(rep)}`);
      });

      await step("u2_reliable_full_reload", async () => {
        const rel = await client.appUpdateReload({ reason: "e2e final reliable full reload" });
        assert.equal(rel.ok, true, `app.update.reload failed: ${JSON.stringify(rel)}`);
      });
    }
  );

  assert.equal(report.ok, true);
  const { run, attempts, steps } = report.data as {
    run: { run_id: string; status: string };
    attempts: { attempt_id: string; attempt_index: number; status: string }[];
    steps: { attempt_id: string; status: string }[];
  };
  assert.equal(run.status, "passed");
  assert.equal(attempts.length, 1, "a normal run must not create an implicit retry");
  const [attempt] = attempts;
  assert(attempt && attempt.attempt_index === 1 && attempt.status === "passed");
  assert(steps.length > 0);
  assert(steps.every(step => step.attempt_id === attempt.attempt_id && step.status === "passed"));
  const summary = {
    ok: true,
    suite: "pr20-pr21-live-e2e",
    testRunId: run.run_id,
    recordingId,
    replayId,
    forkReplayId,
    hmrStatus,
  };
  if (outPath) {
    fs.writeFileSync(outPath, JSON.stringify(summary, null, 2) + "\n");
  }
  console.log("LIVE_INTERVENTION_REPLAY_E2E_PASS:" + JSON.stringify(summary));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
