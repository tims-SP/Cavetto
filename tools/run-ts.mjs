#!/usr/bin/env node
/**
 * Zero-overhead TypeScript runner powered by already-installed esbuild + Node 22.
 */
import { build } from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";

const [, , entry, ...restArgs] = process.argv;
if (!entry) {
  console.error("Usage: node tools/run-ts.mjs <file.ts> [args...]");
  process.exit(2);
}

const absEntry = path.resolve(entry);
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "cavetto-ts-run-"));
const outFile = path.join(tmpDir, "bundle.mjs");

try {
  const cwdModules = path.join(process.cwd(), "node_modules");
  if (fs.existsSync(cwdModules)) {
    fs.symlinkSync(cwdModules, path.join(tmpDir, "node_modules"), "dir");
  }
  await build({
    entryPoints: [absEntry],
    outfile: outFile,
    bundle: true,
    platform: "node",
    target: "node22",
    format: "esm",
    packages: "external",
    sourcemap: "inline",
    logLevel: "silent",
  });

  const res = spawnSync(process.execPath, [outFile, ...restArgs], {
    stdio: "inherit",
    env: process.env,
  });
  process.exitCode = res.status ?? 1;
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
