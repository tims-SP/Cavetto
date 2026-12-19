import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { alive, projectLock, readInfo } from "../project-dev.mjs";

function project(t) {
  const root = mkdtempSync(path.join(os.tmpdir(), "Cavetto 调试 "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
}

test("only a launcher holding its own project lock can release it", async t => {
  const root = project(t);
  const native = await projectLock(root, "native", 0);
  const web = await projectLock(root, "web", 0);
  const owner = path.join(root, ".cavetto/native.lock");
  await assert.rejects(projectLock(root, "native", 0), /Project busy/);
  web();
  assert(existsSync(owner));
  native();
  const other = await projectLock(root, "native", 0);
  const replacement = readFileSync(owner, "utf8");
  native();
  assert.equal(readFileSync(owner, "utf8"), replacement);
  other();
  assert(!existsSync(owner));
});

test("the next builder can recover a dead process's lock but cannot erase a malformed record", async t => {
  const root = project(t);
  const release = await projectLock(root, "build-debug", 0);
  const file = path.join(root, ".cavetto/build-debug.lock");
  release();
  const child = spawnSync(process.execPath, ["-e", ""], { timeout: 20_000 });
  assert.equal(child.status, 0);
  assert(!alive(child.pid));
  writeFileSync(file, JSON.stringify({ pid: child.pid, token: randomUUID() }));
  const next = await projectLock(root, "build-debug", 0);
  assert.equal(JSON.parse(readFileSync(file, "utf8")).pid, process.pid);
  next();
  writeFileSync(file, '{"pid":0}');
  await assert.rejects(projectLock(root, "build-debug", 0), /Invalid project lock/);
  assert.equal(readFileSync(file, "utf8"), '{"pid":0}');
});

test("ready descriptors require a process and session, malformed contents stay private", t => {
  const file = path.join(project(t), "ready.json");
  const valid = { schema: "cavetto-runtime-ready/v1", pid: process.pid, session_id: "s" };
  assert.equal(readInfo(file), null);
  writeFileSync(file, JSON.stringify(valid));
  assert.deepEqual(readInfo(file), valid);
  for (const changes of [{ schema: "" }, { pid: 0 }, { pid: -1 }, { session_id: "" }]) {
    writeFileSync(file, JSON.stringify({ ...valid, ...changes }));
    assert.throws(() => readInfo(file), /Invalid ready descriptor/);
  }
  writeFileSync(file, "sensitive text " + randomUUID());
  assert.throws(() => readInfo(file), error => error.message === "Invalid ready descriptor " + file);
});
