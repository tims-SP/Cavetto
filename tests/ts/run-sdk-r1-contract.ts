#!/usr/bin/env node
/**
 * R1.1 + DT0.7 contract test for both TS source (`packages/cavetto-test-sdk/src/index.ts`)
 * and shipped JS (`packages/cavetto-test-sdk/index.mjs`).
 */
import assert from "node:assert/strict";
import http from "node:http";
import { randomUUID } from "node:crypto";
import { inspect } from "node:util";
import { CavettoTestSdkClient as TsClient, type ScenarioSpec } from "../../packages/cavetto-test-sdk/src/index.ts";
import { CavettoTestSdkClient as MjsClient } from "../../packages/cavetto-test-sdk/index.mjs";

const testToken = randomUUID();

type RpcCallRecord = { method: string; params: Record<string, unknown> };

async function withMockRpcServer(
  handler: (method: string, params: Record<string, unknown>) => { ok: boolean; data?: unknown; error?: unknown },
  fn: (endpoint: string) => Promise<void>
) {
  const srv = http.createServer((req, res) => {
    let raw = "";
    req.setEncoding("utf8");
    req.on("data", (c) => (raw += c));
    req.on("end", () => {
      const parsed = JSON.parse(raw);
      const out = handler(parsed.method, parsed.params || {});
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify(out));
    });
  });
  await new Promise<void>((resolve) => srv.listen(0, "127.0.0.1", resolve));
  const addr = srv.address() as { port: number };
  try {
    await fn(`http://127.0.0.1:${addr.port}`);
  } finally {
    srv.close();
  }
}

async function testAuthentication(ClientCtor: typeof TsClient) {
  const original = process.env.CAVETTO_DEV_RUNTIME_TOKEN;
  const envToken = randomUUID();
  let expected: string = envToken;
  let status = 200;
  let requests = 0;
  const server = http.createServer((request, response) => {
    requests++;
    request.resume();
    const authenticated = request.headers.authorization === "Bearer " + expected;
    response.writeHead(authenticated ? status : 403);
    if (status === 202) response.end(JSON.stringify({ ok: false, error: { message: request.headers.authorization } }));
    else response.end(status === 200 ? JSON.stringify({ ok: authenticated }) : request.headers.authorization);
  });
  await new Promise<void>(resolve => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  assert(address && typeof address !== "string");
  const endpoint = "http://127.0.0.1:" + address.port;
  try {
    delete process.env.CAVETTO_DEV_RUNTIME_TOKEN;
    assert.throws(() => new ClientCtor({ endpoint }), /CAVETTO_DEV_RUNTIME_TOKEN/);
    process.env.CAVETTO_DEV_RUNTIME_TOKEN = envToken;
    for (const invalid of ["", " ", "x\r\ny", "x".repeat(1025), "密"]) {
      assert.throws(() => new ClientCtor({ endpoint, token: invalid }), /CAVETTO_DEV_RUNTIME_TOKEN/);
    }
    assert.equal(requests, 0);
    const inherited = new ClientCtor({ endpoint });
    assert(!JSON.stringify(inherited).includes(envToken));
    assert(!inspect(inherited).includes(envToken));
    assert((await inherited.status()).ok);
    expected = testToken;
    const explicit = new ClientCtor({ endpoint, token: testToken });
    assert((await explicit.status()).ok);
    status = 401;
    await assert.rejects(explicit.status(), (error: unknown) =>
      error instanceof Error && error.message.includes("HTTP 401") && !error.message.includes(testToken));
    status = 201;
    await assert.rejects(explicit.status(), (error: unknown) =>
      error instanceof Error && error.message.includes("Invalid JSON") && !error.message.includes(testToken));
    status = 202;
    await assert.rejects(explicit.waitForId("test"), (error: unknown) =>
      error instanceof Error && error.message === "Bearer [REDACTED]");
    assert.equal(requests, 5);
  } finally {
    if (original === undefined) delete process.env.CAVETTO_DEV_RUNTIME_TOKEN;
    else process.env.CAVETTO_DEV_RUNTIME_TOKEN = original;
    server.close();
  }
}

async function testDispatchEvidence(ClientCtor: typeof TsClient) {
  const operationId = randomUUID();
  const trace = { trace_id: randomUUID(), span_id: randomUUID() };
  const input = {
    receipt: { operation_id: operationId, ...trace, overall_ok: true, stages: {} },
    outcome: {
      route: "host_input", eventDispatched: true, sequence: 12, routedPublicId: "send",
      sceneRevision: 8, frameId: null, frameChanged: false,
    },
    sceneRevision: 8,
    frameId: null,
  } as const;
  const envelope = {
    envelope_version: 2, payload_version: 1, record_kind: "event", event_name: "host.input.dispatched",
    producer: { kind: "host" }, origin: { actor: "agent" },
    context: { operation_id: operationId, trace, generation_id: "gen-3", session_id: "session" },
    payload: { backend: "rune", input_kind: "click", target_element_id: "send", host_event_id: "12", scene_revision: 8 },
  };
  const event = { store_sequence: 42, envelope };
  let events: unknown[] = [event];
  const calls: RpcCallRecord[] = [];
  await withMockRpcServer(
    (method, params) => {
      calls.push({ method, params });
      return { ok: true, data: { events } };
    },
    async endpoint => {
      const client = new ClientCtor({ endpoint, token: testToken });
      await assert.rejects(client.traceHostInput({
        ...input, receipt: { ...input.receipt, overall_ok: false },
      }), /successful host.input/);
      assert.equal(calls.length, 0);
      assert.deepEqual(await client.traceHostInput(input), {
        backend: "rune", generationId: "gen-3", inputKind: "click", sessionId: "session",
        storeSequence: 42, targetId: "send",
      });
      assert.deepEqual(calls, [{
        method: "trace.query", params: { operationId, eventName: "host.input.dispatched", limit: 2 },
      }]);
      for (const records of [
        [], [event, event],
        [{ ...event, envelope: { ...envelope, envelope_version: 1 } }],
        [{ ...event, envelope: { ...envelope, context: { ...envelope.context, operation_id: "other" } } }],
        [{ ...event, envelope: { ...envelope, context: { ...envelope.context, trace: { ...trace, span_id: "other" } } } }],
        [{ ...event, envelope: { ...envelope, payload: { ...envelope.payload, scene_revision: 9 } } }],
        [{ ...event, envelope: { ...envelope, payload: { ...envelope.payload, host_event_id: "13" } } }],
        [{ ...event, envelope: { ...envelope, origin: { actor: "user" } } }],
      ]) {
        events = records;
        await assert.rejects(client.traceHostInput(input), /host.input.dispatched evidence/);
      }
    },
  );
}

async function testClient(label: string, ClientCtor: typeof TsClient) {
  await testAuthentication(ClientCtor);
  await testDispatchEvidence(ClientCtor);
  // 1. Passing run verifies suiteId, label, runId, passed: true
  const calls: RpcCallRecord[] = [];
  await withMockRpcServer(
    (method, params) => {
      calls.push({ method, params });
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-1" }, attempt: { attempt_id: "tatt-1" } } };
      if (method === "test.step_begin") {
        assert.equal(params.runId, "trun-1");
        assert.equal(params.attemptId, "tatt-1");
        assert.equal(typeof params.label, "string");
        assert.equal(params.name, undefined);
        return { ok: true, data: { step: { step_id: "tstep-1" } } };
      }
      if (method === "test.step_end") {
        assert.equal(params.runId, "trun-1");
        assert.equal(params.stepId, "tstep-1");
        assert.equal(typeof params.passed, "boolean");
        assert.equal(params.status, undefined);
        return { ok: true, data: { step: { step_id: "tstep-1", status: params.passed ? "passed" : "failed" } } };
      }
      if (method === "test.finish") {
        assert.equal(params.runId, "trun-1");
        assert.equal(typeof params.passed, "boolean");
        assert.equal(params.status, undefined);
        return { ok: true, data: { run: { run_id: "trun-1", status: params.passed ? "passed" : "failed" } } };
      }
      if (method === "test.inspect") return { ok: true, data: { run: { run_id: "trun-1", status: "passed" } } };
      return { ok: false, error: { code: "UNKNOWN", message: method } };
    },
    async (endpoint) => {
      const client = new ClientCtor({ endpoint, token: testToken });
      const res = await client.runDebugFirstTest({ suiteName: "s1", testName: "t1" }, async ({ step, attemptId }) => {
        assert.equal(attemptId, "tatt-1");
        assert.equal(await step("alpha", async () => 42), 42);
      });
      assert.equal(res.ok, true);
      assert.equal(calls.find((c) => c.method === "test.start")?.params.suiteId, "s1");
      assert.deepEqual(calls.map(c => c.method), ["test.start", "test.step_begin", "test.step_end", "test.finish", "test.inspect"]);
      assert.equal(calls.find((c) => c.method === "test.step_end")?.params.passed, true);
      assert.equal(calls.find((c) => c.method === "test.finish")?.params.passed, true);
    }
  );

  // 2. Rejected test.step_begin MUST NOT execute step body
  let bodyRan = false;
  await withMockRpcServer(
    (method) => {
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-2", active_attempt_id: "tatt-2" } } };
      if (method === "test.step_begin") return { ok: false, error: { code: "TEST_RUN_PAUSED", message: "paused" } };
      if (method === "test.finish") return { ok: true, data: { run: { run_id: "trun-2", status: "failed" } } };
      return { ok: true, data: {} };
    },
    async (endpoint) => {
      const client = new ClientCtor({ endpoint, token: testToken });
      await assert.rejects(
        () =>
          client.runDebugFirstTest({ suiteName: "s2", testName: "t2" }, async ({ step }) => {
            await step("blocked", async () => {
              bodyRan = true;
            });
          }),
        /test\.step_begin\('blocked'\) failed/
      );
      assert.equal(bodyRan, false, `${label}: step body ran despite rejected step_begin!`);
    }
  );

  // 3. Failing step body sends passed: false on both step_end and finish
  const failCalls: RpcCallRecord[] = [];
  await withMockRpcServer(
    (method, params) => {
      failCalls.push({ method, params });
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-3" }, attempt: { attempt_id: "tatt-3" } } };
      if (method === "test.step_begin") return { ok: true, data: { step: { step_id: "tstep-3" } } };
      if (method === "test.step_end") return { ok: true, data: { step: { step_id: "tstep-3", status: "failed" } } };
      if (method === "test.finish") return { ok: true, data: { run: { run_id: "trun-3", status: "failed" } } };
      return { ok: true, data: {} };
    },
    async (endpoint) => {
      const client = new ClientCtor({ endpoint, token: testToken });
      await assert.rejects(
        () =>
          client.runDebugFirstTest({ suiteName: "s3", testName: "t3" }, async ({ step }) => {
            await step("boom", async () => {
              throw new Error("deliberate failure " + testToken);
            });
          }),
        (error: unknown) => error instanceof Error && error.message === "deliberate failure [REDACTED]"
      );
      assert(!JSON.stringify(failCalls).includes(testToken));
      assert.deepEqual(failCalls.find(c => c.method === "test.step_end")?.params.diagnostics, {
        message: "deliberate failure [REDACTED]",
      });
      assert.equal(failCalls.find((c) => c.method === "test.step_end")?.params.passed, false);
      assert.equal(failCalls.find((c) => c.method === "test.finish")?.params.passed, false);
    }
  );

  // 4. A rejected acknowledgement must not send a second step_end with a different outcome.
  const rejected: RpcCallRecord[] = [];
  await withMockRpcServer(
    (method, params) => {
      rejected.push({ method, params });
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-4" }, attempt: { attempt_id: "tatt-4" } } };
      if (method === "test.step_begin") return { ok: true, data: { step: { step_id: "tstep-4" } } };
      if (method === "test.step_end") return { ok: false, error: { code: "STORE_ERROR", message: "db error" } };
      if (method === "test.finish") return { ok: true, data: { run: { run_id: "trun-4", status: "failed" } } };
      return { ok: true, data: {} };
    },
    async (endpoint) => {
      const client = new ClientCtor({ endpoint, token: testToken });
      await assert.rejects(
        () =>
          client.runDebugFirstTest({ suiteName: "s4", testName: "t4" }, async ({ step }) => {
            await step("db-fail", async () => "ok");
          }),
        /test\.step_end\('db-fail'\) failed/
      );
      assert.deepEqual(rejected.filter(c => c.method === "test.step_end").map(c => c.params.passed), [true]);
      assert.deepEqual(rejected.filter(c => c.method === "test.finish").map(c => c.params.passed), [false]);
    }
  );

  // 5. Slice 2: act / actAt / invoke / waitForId use host.input, framework.invoke, and ui.wait (never ui.act or ui.query loop)
  const s2Calls: RpcCallRecord[] = [];
  await withMockRpcServer(
    (method, params) => {
      s2Calls.push({ method, params });
      if (method === "host.input") return { ok: true, data: { outcome: { route: "host_input" } } };
      if (method === "framework.invoke") return { ok: true, data: { outcome: { route: "framework_invoke" } } };
      if (method === "ui.wait") return { ok: true, data: { satisfied: true, matched: { id: params.id } } };
      return { ok: false, error: { code: "METHOD_NOT_FOUND", message: method } };
    },
    async (endpoint) => {
      const client = new ClientCtor({ endpoint, token: testToken });
      assert.equal((await client.act("save-btn", "click")).ok, true);
      assert.equal((await client.actAt([25, 35], "click")).ok, true);
      assert.equal((await client.invoke("save-btn", "click")).ok, true);
      const w = await client.waitForId("save-btn", 500);
      assert.equal(w.ok, true);
      assert.equal((w.data as { matches: unknown[] }).matches.length, 1);
      assert.deepEqual(
        s2Calls.map((c) => c.method),
        ["host.input", "host.input", "framework.invoke", "ui.wait"]
      );
    }
  );

  // 6. A malformed start reply with a run id still requires a terminal failure.
  const incomplete: RpcCallRecord[] = [];
  await withMockRpcServer(
    (method, params) => {
      incomplete.push({ method, params });
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-6" } } };
      return { ok: method === "test.finish" };
    },
    async (endpoint) => {
      const client = new ClientCtor({ endpoint, token: testToken });
      await assert.rejects(
        client.runDebugFirstTest({ suiteName: "s6", testName: "t6" }, async () => assert.fail("no active attempt")),
        /missing active attempt/
      );
      assert.deepEqual(incomplete.map(c => c.method), ["test.start", "test.finish"]);
      assert.deepEqual(incomplete.at(-1)?.params, { runId: "trun-6", passed: false });
    }
  );
}

async function testInspectorParameters(ClientCtor: typeof TsClient) {
  const calls: RpcCallRecord[] = [];
  await withMockRpcServer((method, params) => { calls.push({ method, params }); return { ok: true, data: {} }; }, async endpoint => {
    const client = new ClientCtor({ endpoint, token: testToken });
    await client.inspectExpand("h-current");
    await client.inspectExpand("h-current", { offset: 50, limit: 1 });
    assert.deepEqual(calls, [
      { method: "inspect.expand", params: { handleId: "h-current" } },
      { method: "inspect.expand", params: { handleId: "h-current", offset: 50, limit: 1 } },
    ]);
  });
}

async function testMotionCompare(ClientCtor: typeof TsClient) {
  const calls: RpcCallRecord[] = [];
  const baseline = { ok: true, data: { tracks: [], snapshot: { tracks: [] } } };
  const errors = ["INVALID_ARGUMENT", "MOTION_ERROR", "PERMISSION_DENIED"];
  let reply: { ok: boolean; data?: unknown; error?: unknown } = { ok: true, data: { diffCount: 0, diffs: [] } };
  await withMockRpcServer((method, params) => {
    calls.push({ method, params });
    return reply;
  }, async endpoint => {
    const client = new ClientCtor({ endpoint, token: testToken });
    assert.deepEqual(await client.motionCompare(baseline), reply);
    assert.deepEqual(await client.motionCompare(baseline, { trackId: "a" }), reply);
    reply = { ok: true, data: { diffCount: 1, diffs: [{ track_id: "a", removed: { track_id: "a" } }] } };
    assert.deepEqual(await client.motionCompare(baseline, { trackId: "a" }), reply);
    for (const code of errors) {
      reply = { ok: false, error: { code, message: "Rejected", retryable: false } };
      assert.deepEqual(await client.motionCompare({ ok: false }, { trackId: "a" }), reply);
    }
    assert.deepEqual(calls, [
      { method: "motion.compare", params: { baseline } },
      ...[baseline, baseline, ...errors.map(() => ({ ok: false }))].map(value => ({
        method: "motion.compare", params: { baseline: value, trackId: "a" },
      })),
    ]);
  });
}

async function testMotionWatch(ClientCtor: typeof TsClient) {
  const calls: RpcCallRecord[] = [];
  const cursor = {
    generationId: "motion-generation", sequence: "18446744073709551615",
    trackId: null, stateDigest: "motion-digest",
  };
  const stale = { ok: false, error: { code: "STALE_CURSOR", message: "Cursor expired", retryable: false } };
  let reject = false;
  await withMockRpcServer((method, params) => {
    assert.equal(method, "motion.watch");
    calls.push({ method, params });
    return reject ? stale : { ok: true, data: { cursor } };
  }, async (endpoint) => {
    const client = new ClientCtor({ endpoint, token: testToken });
    assert.equal((await client.motionWatch()).ok, true);
    const options = { trackId: "motion-track", after: cursor, limit: 2 };
    assert.deepEqual(await client.motionWatch(options), { ok: true, data: { cursor } });
    reject = true;
    assert.deepEqual(await client.motionWatch({ after: cursor }), stale);
    assert.deepEqual(calls, [
      { method: "motion.watch", params: {} },
      { method: "motion.watch", params: options },
      { method: "motion.watch", params: { after: cursor } },
    ]);
  });
}

async function testScenario(ClientCtor: typeof TsClient) {
  const scenario: ScenarioSpec = {
    scenario_id: "settings", scenario_version: "0.1.0", description: "Navigate after restart",
    lifecycle_policy: "restart_app",
    steps: [{ action: "navigate", target_id: "main-tabs-data" }],
    assertions: [{ assertion_id: "chart", target_id: "chart-card", kind: "element_exists", expected: true }],
  };
  const previous = { pid: 12, sessionId: "old-session", processInstanceId: "old-process" };
  const current = { ...scenario, lifecycle_policy: "reuse_session" } satisfies ScenarioSpec;
  const denied = { ok: false, error: { code: "UNSUPPORTED_CAPABILITY" } };
  const passed = { ok: true, data: { outcome: "passed" } };
  const calls: RpcCallRecord[] = [];
  await withMockRpcServer((method, params) => {
    calls.push({ method, params });
    return calls.length === 2 ? denied : passed;
  }, async endpoint => {
    const client = new ClientCtor({ endpoint, token: testToken });
    assert.deepEqual(await client.runScenario(current), passed);
    assert.deepEqual(await client.runScenario(scenario, { restartFrom: previous }), denied);
    const identity = { ...previous, leaseEpoch: 7, unrelated: "private" };
    assert.deepEqual(await client.runScenario(scenario, { restartFrom: identity }), passed);
    assert.deepEqual(calls, [
      { method: "scenario.run", params: { scenario: current } },
      { method: "scenario.run", params: { scenario, restartFrom: previous } },
      { method: "scenario.run", params: { scenario, restartFrom: { ...previous, leaseEpoch: 7 } } },
    ]);
  });
}

async function main() {
  await testScenario(TsClient);
  await testScenario(MjsClient);
  await testMotionCompare(TsClient);
  await testMotionCompare(MjsClient as unknown as typeof TsClient);
  await testMotionWatch(TsClient);
  await testMotionWatch(MjsClient as unknown as typeof TsClient);
  await testInspectorParameters(TsClient);
  await testInspectorParameters(MjsClient as unknown as typeof TsClient);
  await testClient("ts", TsClient);
  await testClient("mjs", MjsClient as unknown as typeof TsClient);
  console.log("SDK_R1_CONTRACT_PASS: ts+mjs");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
