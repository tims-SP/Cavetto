// Spec: docs/specs/runtime-and-core.md §1. Run with two builds of examples/startup
// (default and --features devtools) and the same trusted local JS bundle.
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";

const [a, b, bundle] = process.argv.slice(2).map(value => resolve(value));
assert(a && b && bundle, "Usage: node tests/stencil-config.mts startup-a startup-b bundle.js");
const root = mkdtempSync(join(tmpdir(), "cavetto-stencil-"));
const cache = join(root, "stencil-cache");
const entries = () => readdirSync(cache).filter(name => name.endsWith(".stencil"));

function launch(binary: string, step: string, expected: "cold" | "warm" | "engine" | "decode") {
  const output = execFileSync(binary, [root, bundle], {encoding: "utf8", timeout: 45000});
  const {ok, scene, stats} = JSON.parse(output);
  const {hits, misses, compiles, invalidations, last_decodes, last_cache_failures} = stats;
  console.log(step, JSON.stringify({scene, hits, misses, compiles, invalidations, last_decodes, last_cache_failures}));
  assert(ok && scene > 0, step);
  const warm = Number(expected === "warm");
  const invalid = Number(expected === "engine" || expected === "decode");
  assert.deepEqual([hits, misses, compiles, invalidations, last_decodes],
    [warm, 1 - warm, 1 - warm, invalid, warm + Number(expected === "decode")], step);
  const failures = expected === "engine" ? [{invalid: {reason: "engine", cleanup_error: null}}]
    : expected === "decode" ? ["decode"] : [];
  assert.deepEqual(last_cache_failures, failures, step);
}

try {
  launch(a, "A initial", "cold");
  const [first] = entries();
  assert.equal(entries().length, 1);
  const path = join(cache, first);
  const original = readFileSync(path);
  launch(b, "B independent", "cold");
  assert.equal(entries().length, 2);
  const second = entries().find(name => name !== first);
  assert(second);
  const other = readFileSync(join(cache, second));
  assert.deepEqual(readFileSync(path), original);
  launch(a, "A reused", "warm");

  writeFileSync(path, other);
  launch(a, "B envelope at A path", "engine");
  launch(a, "A repaired", "warm");

  // Keep B's payload and its valid checksum but give it A's outer engine tag.
  // SpiderMonkey itself must still reject the incompatible XDR build ID.
  const mixed = Buffer.from(other);
  original.copy(mixed, 8, 8, 40);
  writeFileSync(path, mixed);
  launch(a, "B payload inside A envelope", "decode");
  launch(a, "A reusable after decode failure", "warm");
  launch(b, "B untouched", "warm");
  assert.deepEqual(readFileSync(join(cache, second)), other);
  assert.equal(entries().length, 2);
} finally {
  rmSync(root, {recursive: true, force: true});
}
