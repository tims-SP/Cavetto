#!/usr/bin/env node
/**
 * Guard the Web Preview ABI: every `cavetto_web_*` export of the compiled
 * Rune host must be requested by the browser runtime, and vice versa.
 *
 * wasm-bindgen appends a build-hash suffix to exported names, so both sides are
 * normalized to the bare symbol before comparison. This catches the class of
 * drift where the Rust host gains or drops an export while
 * `platforms/web/cavetto-web-runtime.js` keeps importing the old set.
 */
import fs from "node:fs";
import { execFileSync } from "node:child_process";
import path from "node:path";
import process from "node:process";
import { generatedModules } from "./project-dev.mjs";
import { verifyWebABI } from "./web-abi.mjs";

const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const hit = args.find(a => a.startsWith(`--${name}=`));
  return hit ? hit.slice(name.length + 3) : fallback;
};

const modules = opt("modules", "");
if (modules) {
  try {
    const { snippets } = generatedModules(modules, opt("name", ""));
    fs.writeFileSync(1, JSON.stringify(snippets));
    process.exit(0);
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}

// Rune's Web host fetches the full Inter faces before the first frame.
// Follow the dependency actually resolved in Cargo.lock
// so an external git checkout is not needed for Web or benchmark builds.
function stageFonts(destination) {
  const metadata = JSON.parse(execFileSync("cargo", [
    "metadata", "--format-version", "1", "--locked", "--filter-platform", "wasm32-unknown-unknown",
  ], { encoding: "utf8", maxBuffer: 32 * 1024 * 1024 }));
  const matches = metadata.packages.filter(pkg => pkg.name === "rune-text-fonts");
  if (matches.length !== 1) throw Error("Expected exactly one resolved rune-text-fonts package");
  const assets = path.join(path.dirname(matches[0].manifest_path), "assets");
  fs.mkdirSync(destination, { recursive: true });
  const files = ["Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf", "Inter-LICENSE.txt"];
  for (const name of files) {
    const source = path.join(assets, name.endsWith(".ttf") ? "web" : "", name);
    const file = path.join(destination, name);
    const temporary = file + ".tmp-" + process.pid;
    fs.copyFileSync(source, temporary, fs.constants.COPYFILE_EXCL);
    try {
      fs.renameSync(temporary, file);
    } finally {
      fs.rmSync(temporary, { force: true });
    }
  }
  console.log("Rune Inter fonts and license staged in " + destination);
}

const fontsOnly = opt("stage-fonts-only", "");
if (fontsOnly) {
  stageFonts(fontsOnly);
  process.exit(0);
}
const wasmPath = opt("wasm", path.join(process.env.CARGO_TARGET_DIR || "target",
  "wasm32-unknown-unknown/release/cavetto_rune_web_host.wasm"));
const runtimePath = opt("runtime", "platforms/web/cavetto-web-runtime.js");

for (const [label, file] of [["wasm host artifact", wasmPath], ["web runtime", runtimePath]]) {
  if (!fs.existsSync(file)) {
    console.error(`FAIL: ${label} not found: ${file}`);
    process.exit(1);
  }
}

const video = opt("video", "");
const binding = opt("binding", "");
let count;
try {
  count = verifyWebABI(fs.readFileSync(wasmPath), video ? fs.readFileSync(video) : null,
    fs.readFileSync(runtimePath, "utf8"), binding ? fs.readFileSync(binding, "utf8") : undefined);
} catch (error) {
  console.error("FAIL: " + (error instanceof Error ? error.message : String(error)));
  process.exit(1);
}
if (video) console.log("OK: Web video reactor and shared subtitle hooks");
if (args.includes("--stage-fonts")) stageFonts("pkg");

console.log(
  `OK: ${count} cavetto_web_* symbols match between ${path.basename(wasmPath)} and ${path.basename(runtimePath)}`,
);
