// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
import assert from "node:assert/strict";
import { createHash, randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { publicMediaReceipt, receiptText } from "../../apps/foundation/media-selection.ts";

const source = readFileSync("platforms/web/cavetto-foundation.js", "utf8");
function section(start: string, end: string) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from);
  assert.ok(from >= 0 && to > from, start);
  return source.slice(from, to);
}

// Use the provider's own source check, publication, readback and conflict handling.
const provider = new vm.Script(`(() => {
  ${section("const indexes = {images:", "const mediaRecoveryKeys =")}
  ${section("function unchangedExportConflict(", "async function updateMedia(")}
  ${section("async function readImage(", "async function previewImage(")}
  ${section("async function applyImages(", "function booksVisible(")}
  return applyImages;
})()`);
const sha = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");
const original = new Uint8Array([1, 2, 3, 4]);
const id = sha(original).slice(0, 16);
const path = "/private/source.png";
const file = `Documents/images/image-${id}.png`;
const modes = ["missing", "changed", "target", "readback", "conflict", "saved"];
const selected = process.env.L72_CASE;
assert.ok(!selected || modes.includes(selected), "Unknown L72_CASE");
for (const mode of modes) {
  if (selected && mode !== selected) continue;
  let writes = 0;
  let commits = 0;
  const reads: string[] = [];
  const library = {
    async readHome(name: string) {
      reads.push(name);
      if (name === path) {
        if (mode === "missing") throw new Error(path + " not found");
        return mode === "changed" ? new Uint8Array([4, 3, 2, 1]) : original;
      }
      // The right length alone is insufficient for a verified receipt.
      return mode === "readback" ? new Uint8Array([1, 3, 2, 4]) : original;
    },
    async writeHome() {
      writes++;
      if (mode === "target") throw new Error("/private/destination denied");
      if (mode === "conflict") throw new Error("conflict: private destination");
    },
    async compareAndStore() { commits++; },
  };
  const apply = provider.runInNewContext({
    library, profile: "debug", IMAGE_LIMIT: 1024, MEDIA_LIMITS: { "images.json": 4096 },
    crypto: { randomUUID }, digest: async (bytes: Uint8Array) => sha(bytes),
    renderImage: async (bytes: Uint8Array) => ({ arrayBuffer: async () => bytes }),
  });
  const action = { action: "images_export", id };
  const result = await apply({ items: [{ id, path, name: "source.png", edits: {} }] }, action);
  const unavailable = mode === "missing" || mode === "changed";
  assert.deepEqual(reads, unavailable || mode === "target" ? [path] : [path, file]);
  assert.equal(writes, unavailable ? 0 : 1, mode);
  assert.equal(commits, 1, mode);
  const receipt = result.receipt;
  const visible = receiptText(receipt);
  if (mode === "readback") {
    assert.equal(receipt.status, "unknown");
    assert.match(visible, /Check Files/);
  } else if (mode === "saved") {
    assert.deepEqual(publicMediaReceipt(receipt), { status: "saved", file, bytes: original.length, sha256: sha(original) });
  } else {
    assert.equal(receipt.reason, unavailable ? "source_unavailable" : "The destination could not be written.", mode);
    assert.match(visible, unavailable ? /Restore.*import.*again/ : mode === "conflict" ? /Existing file/ : /folder access/);
  }
  if (mode === "conflict") {
    assert.equal(await apply(result, action), result);
    assert.equal(commits, 1, "an identical conflict keeps the existing index revision");
  }
  const publicReceipt = publicMediaReceipt({ ...receipt, error: "/private/secret", file: path });
  assert.ok(!JSON.stringify(publicReceipt).includes("/private/"));
  if (unavailable) assert.equal(publicReceipt.reason, "source_unavailable");
  console.log(mode, "PASS");
}
