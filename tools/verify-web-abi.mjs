#!/usr/bin/env node
/**
 * Guard the Web Preview ABI: every `cavetto_web_*` export of the compiled
 * gpui_web host must be requested by the browser runtime, and vice versa.
 *
 * wasm-bindgen appends a build-hash suffix to exported names, so both sides are
 * normalized to the bare symbol before comparison. This catches the class of
 * drift where the Rust host gains or drops an export while
 * `platforms/web/cavetto-web-runtime.js` keeps importing the old set.
 */
import fs from "node:fs";
import path from "node:path";
import process from "node:process";

const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const hit = args.find(a => a.startsWith(`--${name}=`));
  return hit ? hit.slice(name.length + 3) : fallback;
};

const wasmPath = opt("wasm", "target/wasm32-unknown-unknown/release/cavetto_gpui_web_host.wasm");
const runtimePath = opt("runtime", "platforms/web/cavetto-web-runtime.js");

for (const [label, file] of [["wasm host artifact", wasmPath], ["web runtime", runtimePath]]) {
  if (!fs.existsSync(file)) {
    console.error(`FAIL: ${label} not found: ${file}`);
    process.exit(1);
  }
}

const bare = name => name.replace(/_[0-9a-f]{16}$/, "");

const moduleExports = WebAssembly.Module.exports(
  new WebAssembly.Module(fs.readFileSync(wasmPath)),
).map(e => e.name);

const exported = new Set(moduleExports.filter(n => n.startsWith("cavetto_web_")).map(bare));

const source = fs.readFileSync(runtimePath, "utf8");
// Only the import list binds the ABI; body references would mask a symbol that
// was dropped from (or added to) the import statement alone.
const importBlocks = source.match(/import\s[^;]*?from\s*["'][^"']+["']/g) || [];
const abiImports = importBlocks.filter(block => block.includes("cavetto_web_"));
if (abiImports.length === 0) {
  console.error(`FAIL: ${runtimePath} has no import statement for cavetto_web_* symbols`);
  process.exit(1);
}
const imported = new Set(
  (abiImports.join("\n").match(/cavetto_web_[a-z0-9_]+/g) || []).map(bare),
);

if (exported.size === 0) {
  console.error(`FAIL: ${wasmPath} exports no cavetto_web_* symbols`);
  process.exit(1);
}

const missing = [...exported].filter(n => !imported.has(n)).sort();
const extra = [...imported].filter(n => !exported.has(n)).sort();

const show = list => list.join(", ") || "(none)";
if (missing.length || extra.length) {
  console.error("FAIL: Web Preview ABI drift between wasm host and browser runtime");
  if (missing.length) console.error(`  exported by host, unused by runtime: ${show(missing)}`);
  if (extra.length) console.error(`  imported by runtime, missing from host: ${show(extra)}`);
  process.exit(1);
}

console.log(
  `OK: ${exported.size} cavetto_web_* symbols match between ${path.basename(wasmPath)} and ${path.basename(runtimePath)}`,
);
