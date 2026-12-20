// Spec: docs/specs/node-compat.md
// Independent verification using the public Node v24 test material.
// This supplemental run does not produce an official cohort verdict.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync, rmSync} from "node:fs";
import {createRequire} from "node:module";
import {tmpdir} from "node:os";
import {join, resolve} from "node:path";
import {build} from "esbuild";
import config from "./build.cjs";

const [, , source, executable] = process.argv;
if (!source || !executable) throw new Error("Expected Node source checkout and node_async binary");
const require = createRequire(import.meta.url);
interface Material {
  publicKeyBuffer: Buffer;
  privateKeyBuffer: Buffer;
  signature: Buffer;
}
interface RsaVector extends Material {
  algorithm: {name: string; saltLength?: number};
  hash: string;
  plaintext: Buffer;
}
interface EcdsaVector extends Material {
  name: string;
  namedCurve: string;
  hash: string;
  plaintext: Buffer;
}
interface EddsaVector extends Material {
  name: string;
  context?: Uint8Array;
  data: Buffer;
}
const fixture = <T,>(name: string): T[] => {
  const load: () => T[] = require(resolve(source, "test/fixtures/crypto", name));
  return load();
};
const strongDigest = (v: {hash: string}) => /^SHA3?-(256|384|512)$/.test(v.hash);
const ec = process.argv.includes("--ec");
const vectors = ec ? [
  ...fixture<EcdsaVector>("ecdsa").filter(strongDigest).map(v => ({
    ...v, description: {name: v.name, namedCurve: v.namedCurve}, algorithm: {name: v.name, hash: v.hash},
    label: [v.name, v.namedCurve, v.hash].join("/"), deterministic: false,
  })),
  ...fixture<EddsaVector>("eddsa").filter(v => !v.context?.byteLength).map(v => ({
    ...v, description: {name: v.name}, algorithm: {name: v.name}, plaintext: v.data,
    label: v.name, deterministic: true,
  })),
] : ["rsa_pkcs", "rsa_pss"].flatMap(name =>
  fixture<RsaVector>(name).filter(strongDigest).map(v => ({
    ...v, description: {name: v.algorithm.name, hash: v.hash},
    label: [v.algorithm.name, v.hash, v.algorithm.saltLength].join("/"), deterministic: !v.algorithm.saltLength,
  })));
const cases = vectors.map(v => v.label);
assert.equal(vectors.length, ec ? 20 : 18);
assert.equal(new Set(cases).size, vectors.length);

const dir = mkdtempSync(join(tmpdir(), "cavetto-rsa-"));
try {
  const outfile = join(dir, "interop.js");
  const contents = `
    const harness = require("./official-common.cjs");
    const assert = require("assert/strict");
    const {subtle} = require("crypto").webcrypto;
    harness.init({}, "interop.js", "eA==");
    (async () => {
      for (const vector of ${JSON.stringify(vectors)}) {
        const {algorithm, description, label} = vector;
        const msg = Buffer.from(vector.plaintext);
        const sig = Buffer.from(vector.signature);
        const pub = await subtle.importKey("spki", Buffer.from(vector.publicKeyBuffer),
          description, false, ["verify"]);
        const priv = await subtle.importKey("pkcs8", Buffer.from(vector.privateKeyBuffer),
          description, false, ["sign"]);
        assert(await subtle.verify(algorithm, pub, sig, msg), label + " reference");
        const signed = await subtle.sign(algorithm, priv, msg);
        if (vector.deterministic) assert.deepEqual(Buffer.from(signed), sig, label + " deterministic");
        assert(await subtle.verify(algorithm, pub, signed, msg), label + " round trip");
        assert.equal(signed.byteLength, sig.byteLength, label + " signature size");
        const changed = Buffer.from(msg);
        changed[0] ^= 1;
        assert(!await subtle.verify(algorithm, pub, sig, changed), label + " modified message");
        assert(!await subtle.verify(algorithm, pub, sig.subarray(1), msg), label + " truncated signature");
        if (algorithm.name === "ECDSA") {
          await assert.rejects(subtle.verify({name:"ECDSA",hash:"sha256"}, pub, sig, msg),
            {name:"NotSupportedError",message:/Unrecognized algorithm name/});
        }
        sig[0] ^= 1;
        assert(!await subtle.verify(algorithm, pub, sig, msg), label + " modified signature");
      }
    })().then(harness.common.mustCall(), harness.fail);
    harness.bodyDone();
  `;
  const here = import.meta.dirname;
  await build({...config.base, stdin: {contents, resolveDir: here}, outfile, plugins: [config.app]});
  const run = spawnSync(resolve(executable), [join(here, "dist/bootstrap.js"), outfile, dir], {
    env: {BENCH_DENY: "1", BENCH_APP_FILES: "1"}, encoding: "utf8", timeout: 20000,
  });
  assert.ifError(run.error);
  const line = /^result=(.+)$/m.exec(run.stdout)?.[1];
  assert(line, run.stderr);
  const result: {verdict: string; must_calls: number; error?: string} = JSON.parse(line);
  assert.equal(result.verdict, "PASS", result.error);
  assert.equal(result.must_calls, 1);
  assert.equal(run.status, 0, run.stderr);
  console.log(JSON.stringify({suite: ec ? "supplemental-ec-vectors" : "supplemental-rsa-vectors", passed: cases.length, cases}));
} finally {
  rmSync(dir, {recursive: true, force: true});
}
