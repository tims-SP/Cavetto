import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { nativePlan } from "../dev-core.mjs";

test("Foundation defaults, explicit feed, profile, and session settings", () => {
  const plan = nativePlan([]);
  assert.equal(plan.buildProfile, "release");
  assert.ok(plan.hostArgs.includes("apps/foundation/welcome.xml"));
  assert.equal(plan.hostArgs.includes("--listen"), false);
  const dev = nativePlan(["--control", "--feed=data.xml", "--profile", "debug", "--ready-file=x"]);
  assert.equal(dev.buildProfile, "debug");
  assert.ok(dev.hostArgs.includes("dist/shell.debug.js"));
  assert.equal(dev.hostArgs.includes("--feed"), false);
  assert.equal(dev.hostArgs.includes("--ready-file"), false);
  assert.ok(dev.hostArgs.includes("127.0.0.1:0"));
  const installed = nativePlan(["--installation", "abc", "--publisher-key", "test.pub"]);
  assert.equal(installed.buildProfile, null);
  assert.equal(installed.hostArgs.includes("--data-dir"), false);
  assert.equal(installed.hostArgs.includes("--bundle"), false);
});

test("a developer bundle uses its own sidecar, never the default workspace", t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "Cavetto 第三方 "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bundle = path.join(dir, "custom name.js");
  writeFileSync(bundle + ".manifest.json", JSON.stringify({ framework: "solid", build_profile: "debug" }));
  const plan = nativePlan(["--bundle", bundle, "--control"]);
  assert.equal(plan.buildProfile, null);
  assert.ok(plan.hostArgs.includes(bundle));
  assert.ok(plan.hostArgs.includes("debug"));
  assert.ok(plan.hostArgs.includes("solid"));
  assert.equal(plan.hostArgs.includes("--feed"), false);
  assert.ok(!plan.hostArgs.includes(".cavetto/core"));
});

test("project launcher refuses incompatible or ambiguous options", t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "project "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  assert.throws(() => nativePlan(["--project", dir]), /cavetto.json/);
  writeFileSync(path.join(dir, "cavetto.json"), "{}");
  assert.deepEqual(nativePlan(["--project=" + dir, "--no-watch", "--control", "--tls"]),
    { project: dir, noWatch: true, control: true, tls: true });
  assert.throws(() => nativePlan(["--project", dir, "--bundle=x"]), /Use --project/);
  assert.throws(() => nativePlan(["--project", dir, "--project", dir]), /Use --project/);
  assert.throws(() => nativePlan(["--project", "--tls"]), /Missing value/);
});

test("Node selection cannot be lost or widened on a prebuilt application", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "node-scope-"));
  try {
    const bundle = path.join(dir, "app.js");
    const args = ["--bundle", bundle];
    writeFileSync(bundle + ".manifest.json", JSON.stringify({ artifact_id: "books:release", node_compat: true }));
    assert.throws(() => nativePlan([...args, "--node-compat=shell"]), /Node/);
    assert.throws(() => nativePlan([...args, "--node-compat="]), /Node/);
    assert.throws(() => nativePlan([...args, "--node-compat", "--node-compat"]), /Node/);
    assert.throws(() => nativePlan(["--installation=x", "--publisher-key=z", "--node-compat"]), /Node/);
    assert.deepEqual(nativePlan([...args, "--node-compat=books"]).nodeFlags, ["--node-compat=books"]);
    const plan = nativePlan(["--node-compat=feed-reader", "--node-worker=./worker.ts"]);
    assert.equal(plan.nodeFlags.length, 2);
    const entries = ["--node-main=./main.cjs", "--node-loader=./hooks.mjs"];
    const flags = ["--node-compat=books", ...entries];
    const build = nativePlan(flags);
    assert.deepEqual(build.nodeFlags, flags);
    assert.deepEqual(build.hostArgs.filter(arg => arg.startsWith("--node-")), [flags[0]]);
    assert.throws(() => nativePlan([...args, ...flags]), /bundled/);
    assert.throws(() => nativePlan(["--node-compat=books,shell", ...entries]), /one native/);
    assert.deepEqual(plan.hostArgs.filter(arg => arg.startsWith("--node-")), ["--node-compat=feed-reader"]);
    assert.ok(nativePlan([...args, "--node-compat"]).hostArgs.includes("--node-compat=books"));
    assert.throws(() => nativePlan([...args, "--profile=debug", "--node-compat=books"]), /Node/);
    writeFileSync(bundle + ".manifest.json", JSON.stringify({ artifact_id: "books:debug:extra", node_compat: true }));
    assert.throws(() => nativePlan([...args, "--node-compat=books"]), /Node/);
    assert.throws(() => nativePlan([...args, "--node-compat"]), /Node/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
