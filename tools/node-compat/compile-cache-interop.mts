// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {existsSync,mkdirSync,mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = resolve(process.argv[2] ?? "");
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const work = mkdtempSync(join(tmpdir(), "cavetto-cache-"));
const appStorage = join(work, "app");
mkdirSync(appStorage, {recursive: true});
const bootstrap = join(import.meta.dirname, "dist/bootstrap.js");
const report = `const report = value => {
  const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
  if (typeof cavettoEmit === "function") {
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
  } else console.log("result=" + json);
};`;
const prelude = `const m = process.getBuiltinModule("module");
const fs = process.getBuiltinModule("fs");
const path = process.getBuiltinModule("path");
const base = path.resolve("cache-root");`;
const enableBody = `fs.mkdirSync(base, {recursive: true});
const marker = path.join(base, "preserved.txt");
const markerText = "preexisting marker";
fs.writeFileSync(marker, markerText);
const inactiveFlush = m.flushCompileCache();
const before = m.getCompileCacheDir();
const enabled = m.enableCompileCache({directory: base});
const enabledDir = m.getCompileCacheDir();
const repeat = m.enableCompileCache({directory: base});
const flushUndefined = [m.flushCompileCache() === undefined, m.flushCompileCache() === undefined];
const markerPreserved = fs.existsSync(marker) && fs.readFileSync(marker, "utf8") === markerText;
report({
  status: "PASS",
  inactiveFlush: inactiveFlush === undefined,
  beforeIsUndefined: before === undefined,
  enabledDirectory: enabled.directory,
  sameDir: enabled.directory === base,
  enabledStatus: enabled.status,
  enabledDir,
  parentIsBase: typeof enabledDir === "string" && path.dirname(enabledDir) === base,
  dirIsVersioned: typeof enabledDir === "string" && path.basename(enabledDir).length > 0,
  dirCreated: typeof enabledDir === "string" && fs.existsSync(enabledDir),
  markerPreserved,
  repeatStatus: repeat.status,
  repeatDirectory: repeat.directory,
  repeatSame: repeat.directory === enabledDir,
  flushUndefined,
});`;
const fail = `catch (error) { report({status: "FAIL", message: String(error), stack: error.stack}); }`;
const enableScript = (body: string) => `${report}
try {
${prelude}
${body}
} ${fail}`;
const main = join(work, "main.cjs");
writeFileSync(main, enableScript(enableBody));
const disabled = join(work, "disabled.cjs");
writeFileSync(disabled, enableScript((enableBody.match(/const inactiveFlush[\s\S]*?const repeat = [^\n]*\n/)![0]) +
`const dir = m.getCompileCacheDir();
report({status: "PASS", statusCode: enabled.status, directory: enabled.directory, dir, inactiveFlush: inactiveFlush === undefined});`));
const blocked = join(work, "blocked.cjs");
writeFileSync(blocked, enableScript(`fs.writeFileSync("blocked-file", "x");
const res = m.enableCompileCache(path.resolve("blocked-file"));
const dir = m.getCompileCacheDir();
report({status: "PASS", result: {status: res.status, message: res.message}, dir});`));
const startup = join(work, "startup.cjs");
writeFileSync(startup, `${report}
try {
${prelude}
const configured = path.resolve(process.env.NODE_COMPILE_CACHE);
const dir = m.getCompileCacheDir();
const repeated = m.enableCompileCache();
report({
  status: "PASS", configured, dir,
  parent: typeof dir === "string" && path.dirname(dir) === configured,
  dirIsVersioned: typeof dir === "string" && path.basename(dir).length > 0,
  repeat: repeated.status,
  repeatDirectory: repeated.directory,
  repeatSame: repeated.directory === dir,
});
} ${fail}`);
const hit = join(work, "hit.cjs");
writeFileSync(hit, `${report}
report({status: "PASS"});`);
const nativeNegative = join(work, "native-negative.cjs");
writeFileSync(nativeNegative, `${report}
try {
${prelude}
const dirBefore = m.getCompileCacheDir();
let writeAccess = "";
try { fs.writeFileSync(path.join(process.cwd(), "probe.txt"), "x"); }
catch (error) { writeAccess = String(error?.code ?? error?.message ?? error); }
const res = m.enableCompileCache(base);
const dirAfter = m.getCompileCacheDir();
const flush = m.flushCompileCache();
report({
  status: "PASS",
  nodeCompileCache: process.env.NODE_COMPILE_CACHE ?? null,
  benchVisible: Object.prototype.hasOwnProperty.call(process.env, "BENCH_CACHE_DIR"),
  dirBeforeUndefined: dirBefore === undefined,
  writeEacces: writeAccess === "EACCES",
  enableStatus: res.status,
  dirAfterUndefined: dirAfter === undefined,
  flushUndefined: flush === undefined,
});
} ${fail}`);

type Packet = Record<string, unknown>;
type Engine = "node" | "native";

function spawnRun(cmd: string, args: string[], env: Record<string, string> = {}, cwd = work, nativeAppFiles?: string) {
  const clean: Record<string, string> = {...(process.env as Record<string, string>)};
  for (const key of ["PRE_FILE", "NODE_COMPILE_CACHE", "NODE_DISABLE_COMPILE_CACHE", "NODE_OPTIONS", "BENCH_CACHE_METRICS", "BENCH_CACHE_DIR", "BENCH_DISABLE_CACHE"]) delete clean[key];
  const envValues: Record<string, string> = {...clean, BENCH_DENY: "1", BENCH_APP_FILES: "1", ...env};
  if (nativeAppFiles !== undefined) {
    if (nativeAppFiles === "") delete envValues.BENCH_APP_FILES;
    else envValues.BENCH_APP_FILES = nativeAppFiles;
  }
  const r = spawnSync(cmd, args, {
    cwd, encoding: "utf8", timeout: 30000,
    env: envValues,
  });
  assert.equal(r.status, 0, `${cmd}: ${r.error?.message ?? (r.stdout + r.stderr).slice(0, 2000)}`);
  return r;
}

function run(engine: Engine, file: string, opts: {cwd?: string, env?: Record<string, string>, metrics?: boolean, nativeAppFiles?: string} = {}) {
  const cmd = engine === "node" ? process.execPath : resolve(executable);
  const args = engine === "node" ? [file] : [bootstrap, file, appStorage];
  const env: Record<string, string> = opts.metrics ? {...opts.env, BENCH_CACHE_METRICS: "1"} : {...opts.env};
  const r = spawnRun(cmd, args, env, opts.cwd ?? work, opts.nativeAppFiles);
  const output = r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(output, `missing result line: ${(r.stdout ?? "").slice(0, 1500)}`);
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", JSON.stringify(packet).slice(0, 1500));
  const hits = opts.metrics ? Number(r.stdout?.match(/^cache_hits=(\d+)$/m)?.[1]) : undefined;
  if (opts.metrics) assert.ok(Number.isInteger(hits), `missing cache_hits line: ${(r.stdout ?? "").slice(0, 1000)}`);
  return {packet, hits};
}

function cleanDir(name: string) {
  const dir = join(work, name);
  rmSync(dir, {recursive: true, force: true});
  mkdirSync(dir, {recursive: true});
  return dir;
}

try {
  const nativeNegativeDir = cleanDir("native-negative");
  const envCacheDir = join(nativeNegativeDir, "env-cache");
  const nativeDenied = run("native", nativeNegative, {
    cwd: nativeNegativeDir,
    env: {BENCH_CACHE_DIR: envCacheDir},
    nativeAppFiles: "",
  });
  const n = nativeDenied.packet;
  assert.equal(n.nodeCompileCache, envCacheDir);
  assert.equal(n.benchVisible, false);
  assert.equal(n.dirBeforeUndefined, true);
  assert.equal(n.writeEacces, true);
  assert.equal(n.enableStatus, 0);
  assert.equal(n.dirAfterUndefined, true);
  assert.equal(n.flushUndefined, true);
  assert.equal(existsSync(envCacheDir), false);

  for (const engine of ["node", "native"] as Engine[]) {
    const dir = cleanDir(`${engine}-manual`);
    mkdirSync(join(dir, "cache-root"));
    const {packet} = run(engine, main, {cwd: dir});
    assert.equal(packet.inactiveFlush, true);
    assert.equal(packet.beforeIsUndefined, true);
    assert.equal(packet.enabledDirectory, engine === "node" ? resolve(dir, "cache-root") : "/cache-root");
    assert.equal(packet.sameDir, true);
    assert.equal(packet.enabledStatus, 1);
    assert.equal(packet.parentIsBase, true);
    assert.equal(packet.dirIsVersioned, true);
    assert.equal(packet.dirCreated, true);
    assert.equal(packet.markerPreserved, true);
    assert.equal(packet.repeatStatus, 2);
    assert.equal(packet.repeatDirectory, packet.enabledDir);
    assert.equal(packet.repeatSame, true);
    assert.deepEqual(packet.flushUndefined, [true, true]);

    const blockedDir = cleanDir(`${engine}-blocked`);
    const {packet: blockedResult} = run(engine, blocked, {cwd: blockedDir});
    assert.deepEqual(blockedResult.result, {status: 0, message: "Cannot create cache directory: not a directory"});
    assert.equal(blockedResult.dir, undefined);
  }

  for (const engine of ["node", "native"] as Engine[]) {
    const dir = cleanDir(`${engine}-disabled`);
    const env = engine === "node" ? {NODE_DISABLE_COMPILE_CACHE: "1"} : {BENCH_DISABLE_CACHE: "1"};
    const {packet} = run(engine, disabled, {cwd: dir, env});
    assert.equal(packet.statusCode, 3);
    assert.equal(packet.directory, undefined);
    assert.equal(packet.dir, undefined);
    assert.equal(packet.inactiveFlush, true);

    const startupDir = join(dir, "startup");
    const disableEnv = engine === "node"
      ? {...env, NODE_COMPILE_CACHE: startupDir}
      : {...env, BENCH_CACHE_DIR: startupDir};
    const dis = run(engine, startup, {cwd: dir, env: disableEnv});
    assert.equal(dis.packet.dir, undefined);
    assert.equal(dis.packet.repeat, 3);
    assert.equal(dis.packet.repeatDirectory, undefined);
    assert.equal(existsSync(startupDir), false);
  }

  for (const engine of ["node", "native"] as Engine[]) {
    const root = join(work, `startup-${engine}`);
    const env = engine === "node" ? {NODE_COMPILE_CACHE: root} : {BENCH_CACHE_DIR: root};
    const {packet} = run(engine, startup, {env});
    assert.equal(packet.configured, resolve(root), `${engine}: startup dir`);
    assert.equal(packet.parent, true);
    assert.equal(packet.dirIsVersioned, true);
    assert.equal(packet.repeat, 2);
    assert.equal(packet.repeatSame, true);
  }

  const hitRoot = cleanDir("hit");
  const cacheA = join(hitRoot, "cache-A");
  const cacheB = join(hitRoot, "cache-B");
  const hits: number[] = [];
  const runHit = (env: Record<string, string>) => {
    const h = run("native", hit, {cwd: hitRoot, env, metrics: true}).hits!;
    hits.push(h);
  };
  runHit({BENCH_CACHE_DIR: cacheA});
  runHit({BENCH_CACHE_DIR: cacheA});
  runHit({BENCH_CACHE_DIR: cacheA});
  runHit({BENCH_CACHE_DIR: cacheB});
  writeFileSync(hit, `${report}\n// changed\nreport({status: "PASS"});`);
  runHit({BENCH_CACHE_DIR: cacheA});
  runHit({BENCH_CACHE_DIR: cacheA});
  assert.deepEqual(hits, [0, 1, 1, 0, 0, 1]);
  console.log(JSON.stringify({status: "PASS", hits}));
} finally {
  rmSync(work, {recursive: true, force: true});
}
