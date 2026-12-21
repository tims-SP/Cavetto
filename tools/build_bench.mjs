#!/usr/bin/env node
/**
 * Build ONLY the dedicated Production benchmark bundle (`bench-solid.prod.js`).
 * Uses NODE_ENV=production + minification, completely isolated from dev runtime bundles.
 */
import fs from "node:fs";
import path from "node:path";
import * as esbuild from "esbuild";
import * as babel from "@babel/core";
import { buildDefines } from "./app-build.mjs";

const OUT_DIR = "dist";
fs.mkdirSync(OUT_DIR, { recursive: true });

const solidBabelPlugin = {
  name: "solid-jsx-bench",
  setup(build) {
    build.onLoad({ filter: /\.[jt]sx$/ }, async (args) => {
      const code = await fs.promises.readFile(args.path, "utf8");
      const out = await babel.transformAsync(code, {
        filename: args.path,
        plugins: [
          ["@babel/plugin-transform-typescript", { isTSX: true, allExtensions: true, allowDeclareFields: true }],
          ["@solidjs/babel-plugin", { moduleName: path.resolve("renderers/solid.js"), generate: "universal", builtIns: ["For", "Show", "Switch", "Match", "Repeat"] }],
        ],
      });
      return { contents: out.code, loader: "js" };
    });
  },
};

const TARGETS = [
  {
    fw: "solid",
    entry: "benchmarks/apps/solid/main.jsx",
    plugins: [solidBabelPlugin],
    conditions: ["browser", "default"],
    extra: {},
  },
];

for (const t of TARGETS) {
  const outfile = path.join(OUT_DIR, `bench-${t.fw}.prod.js`);
  await esbuild.build({
    entryPoints: [t.entry],
    outfile,
    bundle: true,
    format: "iife",
    platform: "neutral",
    target: "es2020",
    minify: true,
    treeShaking: true,
    mainFields: ["browser", "module", "main"],
    conditions: t.conditions,
    define: { ...buildDefines(true), ...t.extra },
    plugins: t.plugins,
    logLevel: "info",
  });
}
