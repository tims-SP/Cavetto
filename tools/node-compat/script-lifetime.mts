// Spec: docs/specs/node-compat.md
// Independent negative controls for the standalone driver, outside the upstream cohorts.
import assert from "node:assert/strict";
import {spawnSync, type SpawnSyncReturns} from "node:child_process";
import {mkdtempSync, rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {build} from "esbuild";
import config from "./build.cjs";

const executable = process.argv[2];
if (!executable) throw new Error("Provide the native node_async executable path");
const here = import.meta.dirname;
const cases: [string, RegExp | number, string][] = [
  ["pending test", /Unfinished top-level tests/, `
    require("node:test")("pending", () => new Promise(() => {}));
  `],
  ["rejected test", /intentional failure/, `
    require("node:test")("failure", async () => { throw Error("intentional failure"); });
  `],
  ["nonzero exit", /1 !== 0/, "process.exitCode = 1;"],
  ["missing callback", /mustCall expected 1 actual 0/, "common.mustCall(() => {});"],
  ["timer references", 1, `
    let fired = 0;
    const t = setTimeout(() => fired++, 500).unref();
    t.ref().unref().refresh();
    assert(!t.hasRef());
    setTimeout(common.mustCall(() => assert.equal(fired, 0)), 10);
    process.on("exit", () => assert.equal(fired, 0));
  `],
  ["file callbacks", 3, `
    let opened = 0, closed = 0;
    const file = "/official-source/test.js";
    fs.open(file, "r", common.mustCall((err, fd) => {
      assert.ifError(err);
      opened++;
      fs.close(fd, common.mustCall(err => { assert.ifError(err); closed++; }));
    }));
    (async () => {
      const handle = await fs.promises.open(file, "r");
      opened++;
      await handle.close();
      closed++;
    })().then(common.mustCall(), harness.fail);
    const fd = fs.openSync(file, "r");
    opened++;
    fs.closeSync(fd);
    closed++;
    process.on("exit", () => assert.deepStrictEqual([opened, closed], [3, 3]));
  `],
];

for (const [name, expected, body] of cases) {
  const dir = mkdtempSync(join(tmpdir(), "cavetto-lifetime-"));
  try {
    const outfile = join(dir, "probe.js");
    const contents = `
      const harness = require("./official-common.cjs"), {common} = harness;
      const fs = require("fs"), assert = require("assert/strict");
      harness.init({}, "test.js", "eA==");
      ${body}
      harness.bodyDone();
    `;
    await build({...config.base, stdin: {contents, resolveDir: here}, outfile, plugins: [config.app]});
    const result: SpawnSyncReturns<string> = spawnSync(resolve(executable), [join(here, "dist/bootstrap.js"), outfile, dir], {
      env: {BENCH_DENY: "1", BENCH_APP_FILES: "1"}, encoding: "utf8", timeout: 4000,
    });
    assert.ifError(result.error);
    const output: string | undefined = /^result=(.+)$/m.exec(result.stdout)?.[1];
    assert(output, name + " " + result.stderr);
    const value: {verdict: string, error?: string, must_calls?: number} = JSON.parse(output);
    if (typeof expected === "number") {
      assert.equal(result.status, 0, name + " " + output);
      assert.equal(value.verdict, "PASS", name);
      assert.equal(value.must_calls, expected, name);
    } else {
      assert.equal(result.status, 1, name);
      assert.equal(value.verdict, "FAIL", name);
      assert.match(value.error ?? "", expected, name);
    }
    console.log("OK", name);
  } finally {
    rmSync(dir, {recursive: true, force: true});
  }
}
