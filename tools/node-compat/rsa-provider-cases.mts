// Spec: docs/specs/node-compat.md
// Run the assertion bodies separately. Neither the upstream sources nor
// the official verdicts are changed, and no provider version is advertised.
import assert from "node:assert/strict";
import {spawnSync, type SpawnSyncReturns} from "node:child_process";
import {mkdtempSync, readFileSync, rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {build} from "esbuild";
import config from "./build.cjs";

const [, , checkout, binary] = process.argv;
if (!checkout || !binary) throw new Error("Expected Node checkout and node_async binary");
const root = resolve(checkout, "test");
const here = import.meta.dirname;
const fixture = "rsa_pss_public_2048_sha256_sha256_16.pem";
const cases = ["rsa-pss-parameters", "publicDecrypt-fails-first-time"];
for (const name of cases) {
  const source = readFileSync(join(root, "parallel", "test-crypto-" + name + ".js"), "utf8");
  const start = source.indexOf("const assert = require('assert');");
  assert(start > 0 && source.slice(0, start).includes("!hasOpenSSL(3)"));
  const dir = mkdtempSync(join(tmpdir(), "cavetto-provider-"));
  try {
    const upstreamFile = join(root, "parallel", "test-crypto-" + name + ".js");
    const reference: SpawnSyncReturns<string> = spawnSync(process.execPath, [upstreamFile], {
      cwd: resolve(checkout),
      encoding: "utf8",
      timeout: 20000,
    });
    assert.ifError(reference.error);
    const referenceOutput=reference.stdout+reference.stderr;
    assert.equal(reference.status,0,referenceOutput);
    assert.doesNotMatch(referenceOutput, /(?:^|\s)#\s*skip(?:ped)?\b/im, "Reference skipped "+name);
    const outfile = join(dir, "case.js");
    const contents = `
      const harness = require("./official-common.cjs");
      harness.init({}, "case.js", "eA==");
      harness.common.mustCall(() => {
        ${source.slice(start)}
      })();
      harness.bodyDone();
    `;
    const pem = readFileSync(join(root, "fixtures/keys", fixture), "utf8");
    await build({...config.base, stdin: {contents, resolveDir: here}, outfile, plugins: [{
      name: "upstream-key",
      setup(b) {
        b.onResolve({filter: /^\.\.\/common\/fixtures$/}, () => ({path: "keys", namespace: "fixture"}));
        b.onLoad({filter: /.*/, namespace: "fixture"}, () => ({contents: `
          exports.readKey = name => {
            if (name !== ${JSON.stringify(fixture)}) throw Error("unexpected key fixture");
            return Buffer.from(${JSON.stringify(pem)});
          };
        `}));
      },
    }, config.app]});
    const run: SpawnSyncReturns<string> = spawnSync(resolve(binary), [join(here, "dist/bootstrap.js"), outfile, dir], {
      env: {BENCH_DENY: "1", BENCH_APP_FILES: "1"}, encoding: "utf8", timeout: 20000,
    });
    assert.ifError(run.error);
    const line: string | undefined = /^result=(.+)$/m.exec(run.stdout)?.[1];
    assert(line, run.stderr || run.stdout);
    const result: {verdict: string; must_calls: number; error?: string} = JSON.parse(line);
    assert.equal(result.verdict, "PASS", result.error);
    assert.equal(result.must_calls, 1);
    assert.equal(run.status, 0, run.stderr);
    console.log(JSON.stringify({suite: "supplemental-rsa", name, verdict: "PASS"}));
  } catch (error) {
    process.exitCode = 1;
    console.log(JSON.stringify({suite: "supplemental-rsa", name, verdict: "FAIL", error: String(error)}));
  } finally {
    rmSync(dir, {recursive: true, force: true});
  }
}
