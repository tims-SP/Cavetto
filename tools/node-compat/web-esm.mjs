// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import path, {join as joinPath, sep} from "node:path";
import {join as bareJoin} from "path";
import * as pathNs from "node:path";
import {syncBuiltinESMExports} from "node:module";
import {createRequire} from "node:module";

const require = createRequire("/app/web-esm.mjs");
const cjs = require("node:path");

export function testWebEsmExports() {
  assert.equal(path, cjs, "default alias identity");
  assert.equal(joinPath, cjs.join, "named alias identity");
  assert.equal(pathNs.default, cjs, "namespace default identity");
  assert.equal(pathNs.join, cjs.join, "namespace named identity");
  assert.equal(sep, cjs.sep, "sep identity");
  assert.equal(bareJoin("a", "b"), path.join("a", "b"), "bare path alias");

  const original = cjs.join;
  try {
    cjs.join = (...parts) => "mutated:" + parts.join("/");
    assert.equal(joinPath("a", "b"), "a/b", "named binding stays unchanged until sync");
    syncBuiltinESMExports();
    assert.equal(joinPath("a", "b"), "mutated:a/b", "named binding refreshed");
    assert.equal(bareJoin("a", "b"), "mutated:a/b", "bare alias refreshed");
    assert.equal(pathNs.join("a", "b"), "mutated:a/b", "namespace binding refreshed");
    assert.equal(path.join("a", "b"), "mutated:a/b", "default binding refreshed");
  } finally {
    cjs.join = original;
    syncBuiltinESMExports();
  }
  assert.equal(joinPath("a", "b"), path.join("a", "b"), "named binding restored");
  assert.equal(pathNs.join("a", "b"), path.join("a", "b"), "namespace binding restored");
  assert.equal(path.join("a", "b"), cjs.join("a", "b"), "default binding restored");
  assert.equal(joinPath, cjs.join, "named alias identity after restore");
  assert.equal(path, cjs, "default alias identity after restore");
}
