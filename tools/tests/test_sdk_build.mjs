import assert from "node:assert/strict";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { buildApplication } from "../app-build.mjs";

async function project(t) {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "Cavetto 编译 "));
  t.after(() => fs.rm(dir, { force: true, recursive: true }));
  const entry = path.join(dir, "src.js");
  const output = path.join(dir, "dist/app.debug.js");
  const map = output + ".map";
  const manifest = output + ".manifest.json";
  const build = () => buildApplication({ entry, output, artifactId: "org.example.notes", framework: "solid", profile: "debug" });
  await fs.writeFile(entry, 'console.log("version one");');
  return { entry, output, map, manifest, build, dist: path.dirname(output) };
}

test("a rejected manifest restores all previous outputs, including the separate source map", async t => {
  const { entry, output, map, manifest, build, dist } = await project(t);
  await build();
  const files = [output, map, manifest];
  const snapshot = () => Promise.all(files.map(file => fs.readFile(file, "utf8")));
  const before = await snapshot();
  await fs.writeFile(entry, 'console.log("version two");');
  const rename = fs.rename;
  const fault = t.mock.method(fs, "rename", async (from, to) => {
    if (to === manifest) throw new Error("manifest commit failed");
    return rename(from, to);
  });
  await assert.rejects(build(), /manifest commit failed/);
  fault.mock.restore();
  assert.deepEqual(await snapshot(), before);
  assert.deepEqual((await fs.readdir(dist)).sort(), files.map(file => path.basename(file)).sort());
  await build();
  const after = await snapshot();
  for (let i = 0; i < before.length; i++) assert.notEqual(after[i], before[i]);
});

test("a partial first build cannot leave a new bundle without a manifest", async t => {
  const { build, manifest, dist } = await project(t);
  const rename = fs.rename;
  t.mock.method(fs, "rename", async (from, to) => {
    if (to === manifest) throw new Error("first commit failed");
    return rename(from, to);
  });
  await assert.rejects(build(), /first commit failed/);
  assert.deepEqual(await fs.readdir(dist), []);
});

test("an existing directory at an output path is preserved and leaves other files untouched", async t => {
  const { build, manifest, dist } = await project(t);
  await fs.mkdir(manifest, { recursive: true });
  await fs.writeFile(path.join(manifest, "notes"), "owned by user");
  await assert.rejects(build());
  assert.equal(await fs.readFile(path.join(manifest, "notes"), "utf8"), "owned by user");
  assert.deepEqual(await fs.readdir(dist), [path.basename(manifest)]);
});

test("a second failure during rollback preserves the recovery copies", async t => {
  const { entry, output, map, manifest, build, dist } = await project(t);
  await build();
  const before = await fs.readFile(output, "utf8");
  const originalMap = await fs.readFile(map, "utf8");
  await fs.writeFile(entry, 'console.log("version two");');
  const rename = fs.rename;
  t.mock.method(fs, "rename", async (from, to) => {
    if (to === manifest) throw new Error("commit failed");
    if (to === output && path.basename(from).startsWith("before-")) throw new Error("restore failed");
    return rename(from, to);
  });
  await assert.rejects(build(), error =>
    error instanceof AggregateError && error.errors.length === 2 && error.message.includes("Recovery files remain"));
  assert.equal(await fs.readFile(map, "utf8"), originalMap, "other files must still be restored");
  const recovery = (await fs.readdir(dist)).filter(file => file.startsWith(".cavetto-"));
  assert.equal(recovery.length, 1);
  const backup = path.join(dist, recovery[0]);
  const stored = await Promise.all((await fs.readdir(backup)).map(file => fs.readFile(path.join(backup, file), "utf8")));
  assert(stored.includes(before));
});
