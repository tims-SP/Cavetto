// Spec: FTR-IFC-007 / docs/specs/motion.md. Verify the real SDK transport preserves cursor identity.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { CavettoTestSdkClient } from "../../packages/cavetto-test-sdk/src/index.ts";

const cursor = { generationId: "generation-test", sequence: "9007199254740993", trackId: "card-x", stateDigest: "0".repeat(64) };
let received: any;
const server = createServer(async (request, response) => {
  const chunks: Buffer[] = [];
  for await (const chunk of request) chunks.push(Buffer.from(chunk));
  received = JSON.parse(Buffer.concat(chunks).toString("utf8"));
  response.setHeader("Content-Type", "application/json");
  response.end(JSON.stringify({ ok: true, data: { cursor, changed: false, events: [] } }));
});
await new Promise<void>(resolve => server.listen(0, "127.0.0.1", resolve));
try {
  const address = server.address();
  assert(address && typeof address !== "string");
  const sdk = new CavettoTestSdkClient({ endpoint: `http://127.0.0.1:${address.port}`, token: "synthetic-test-only" });
  const result = await sdk.motionWatch({ trackId: "card-x", after: cursor, limit: 3 });
  assert.equal(received.method, "motion.watch");
  assert.deepEqual(received.params, { trackId: "card-x", after: cursor, limit: 3 });
  const data = result.data as { cursor: typeof cursor };
  assert.equal(data.cursor.sequence, "9007199254740993");
  assert.equal(data.cursor.trackId, "card-x");
  console.log("PASS real TypeScript motion watch transport: cursor u64 text and track scope preserved");
} finally {
  await new Promise<void>((resolve, reject) => server.close(error => error ? reject(error) : resolve()));
}
