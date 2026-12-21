// Spec: docs/specs/node-compat.md
// process.abort terminates the packaged child with SIGABRT, delivers exit
// before close, cannot be called with new, and is not escaped by exit
// handlers, beforeExit, microtasks, or try/catch. The same script runs under
// real Node and under node_async; results must be equal.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const [, , exe, checkout] = process.argv;
if (!exe || !checkout || process.versions.node !== "24.24.0") {
  throw Error("Expected node_async, Node checkout and Node.js 24.24.0");
}
const dir = mkdtempSync(join(tmpdir(), "cavetto-kill-"));
const here = import.meta.dirname;
const outfile = join(dir, "entry.cjs");
const entry = "/app/entry.cjs";

// The fixture spawns a fresh child from the packaged same source and checks
// the child's abort result, exit/close ordering, and non-constructible abort.
const fixture = String.raw`"use strict";
const assert = require("assert").strict;
const { spawn } = require("child_process");
const { once } = require("events");

function finish(result) {
  const text = JSON.stringify(result);
  if (typeof cavettoEmit === "function") {
    cavettoEmit(JSON.stringify([
      ["create", 1, "fragment", "", ""],
      ["create", 2, "text", "", text],
      ["insert", 1, 2, null],
    ]));
  } else {
    console.log("result=" + text);
  }
}

if (process.argv[2] === "child") {
  process.on("exit", () => process.reallyExit(42));
  process.on("beforeExit", () => process.reallyExit(43));
  Promise.resolve().then(() => process.reallyExit(44));
  try {
    process.abort();
  } catch {
    process.reallyExit(45);
  }
  process.reallyExit(46);
} else {
  const self = typeof cavettoEmit === "function" ? "/app/entry.cjs" : __filename;
  assert.equal(process.abort.prototype, undefined);
  assert.throws(() => new process.abort(), TypeError);

  async function run() {
    const order = [];
    const child = spawn(process.execPath, [self, "child"]);
    const a = once(child, "exit").then((v) => {
      order.push("exit");
      return v;
    });
    const b = once(child, "close").then((v) => {
      order.push("close");
      return v;
    });
    return { exit: await a, close: await b, order };
  }
  run().then(
    (report) => finish({ status: "PASS", payload: JSON.stringify(report) }),
    (error) => {
      finish({ status: "FAIL", error: String(error), stack: error.stack });
      process.exit(1);
    },
  );
}
`;

function run(command: string, args: string[]) {
  const result = spawnSync(command, args, {
    cwd: dir,
    encoding: "utf8",
    timeout: 15000,
    env: {
      ...process.env,
      BENCH_DENY: "1",
      BENCH_NODE_ENTRY_ARGV: JSON.stringify([entry, "child"]),
    },
  });
  assert.equal(
    result.status,
    0,
    result.error?.message ?? (result.stderr + result.stdout).slice(-750),
  );
  return result.stdout;
}
function parse(out: string) {
  const line = out.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(line, out.slice(-400));
  const value = JSON.parse(line);
  assert.equal(value.status, "PASS");
  return JSON.parse(value.payload);
}
function native() {
  return parse(
    run(resolve(exe!), [join(here, "dist/bootstrap.js"), outfile, join(dir, "app")]),
  );
}
function hostOutcome(source: string) {
  writeFileSync(outfile, source);
  const result = spawnSync(
    resolve(exe!),
    [join(here, "dist/bootstrap.js"), outfile, join(dir, "main")],
    { cwd: dir, encoding: "utf8", timeout: 15000, env: { BENCH_DENY: "1" } },
  );
  assert.equal(result.signal, null);
  assert.equal(
    result.status,
    1,
    result.error?.message ?? (result.stderr + result.stdout).slice(-750),
  );
  return result;
}

try {
  writeFileSync(outfile, fixture);
  const reference = parse(run(process.execPath, [outfile]));
  const actual = native();
  assert.deepEqual(actual, reference);

  assert.deepEqual(reference, {
    exit: [null, "SIGABRT"],
    close: [null, "SIGABRT"],
    order: ["exit", "close"],
  });

  const abortOutcome = hostOutcome("process.abort();");
  assert.match(abortOutcome.stderr, /application aborted with signal SIGABRT/);
  const exitOutcome = hostOutcome("process.reallyExit(134);");
  assert.match(exitOutcome.stderr, /application exited with code 134/);
  console.log(JSON.stringify({ status: "PASS", actual }));
} finally {
  rmSync(dir, { recursive: true, force: true });
}
