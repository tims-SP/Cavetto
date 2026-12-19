#!/usr/bin/env node
/**
 * R1.1 + DT0.7 contract test for both TS source (`packages/cavetto-test-sdk/src/index.ts`)
 * and shipped JS (`packages/cavetto-test-sdk/index.mjs`).
 */
import assert from "node:assert/strict";
import http from "node:http";
import { randomUUID } from "node:crypto";
import { inspect } from "node:util";
import { CavettoTestSdkClient as TsClient } from "../../packages/cavetto-test-sdk/src/index.ts";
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
    response.end(status === 200 ? JSON.stringify({ ok: authenticated }) : request.headers.authorization);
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
    assert.equal(requests, 4);
  } finally {
    if (original === undefined) delete process.env.CAVETTO_DEV_RUNTIME_TOKEN;
    else process.env.CAVETTO_DEV_RUNTIME_TOKEN = original;
    server.close();
  }
}

async function testClient(label: string, ClientCtor: typeof TsClient) {
  await testAuthentication(ClientCtor);
  // 1. Passing run verifies suiteId, label, runId, passed: true
  const calls: RpcCallRecord[] = [];
  await withMockRpcServer(
    (method, params) => {
      calls.push({ method, params });
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-1" } } };
      if (method === "test.attempt") return { ok: true, data: { attempt: { attempt_id: "tatt-1" } } };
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
      const res = await client.runDebugFirstTest({ suiteName: "s1", testName: "t1" }, async ({ step }) => {
        await step("alpha", async () => 42);
      });
      assert.equal(res.ok, true);
      assert.equal(calls.find((c) => c.method === "test.start")?.params.suiteId, "s1");
      assert.equal(calls.find((c) => c.method === "test.step_end")?.params.passed, true);
      assert.equal(calls.find((c) => c.method === "test.finish")?.params.passed, true);
    }
  );

  // 2. Rejected test.step_begin MUST NOT execute step body
  let bodyRan = false;
  await withMockRpcServer(
    (method) => {
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-2" } } };
      if (method === "test.attempt") return { ok: true, data: { attempt: { attempt_id: "tatt-2" } } };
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
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-3" } } };
      if (method === "test.attempt") return { ok: true, data: { attempt: { attempt_id: "tatt-3" } } };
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
              throw new Error("deliberate failure");
            });
          }),
        /deliberate failure/
      );
      assert.equal(failCalls.find((c) => c.method === "test.step_end")?.params.passed, false);
      assert.equal(failCalls.find((c) => c.method === "test.finish")?.params.passed, false);
    }
  );

  // 4. Unchecked test.step_end RPC error throws instead of silently succeeding
  await withMockRpcServer(
    (method) => {
      if (method === "test.start") return { ok: true, data: { run: { run_id: "trun-4" } } };
      if (method === "test.attempt") return { ok: true, data: { attempt: { attempt_id: "tatt-4" } } };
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
}

async function main() {
  await testClient("ts", TsClient);
  await testClient("mjs", MjsClient as unknown as typeof TsClient);
  console.log("SDK_R1_CONTRACT_PASS: ts+mjs");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
