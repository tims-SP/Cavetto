#!/usr/bin/env node
/**
 * Build ONLY the 4 dedicated Production benchmark bundles (`bench-{solid,svelte,vue,react}.prod.js`).
 * Uses NODE_ENV=production + minification, completely isolated from dev runtime bundles.
 */
import fs from "node:fs";
import path from "node:path";
import * as esbuild from "esbuild";
import * as babel from "@babel/core";
import * as svelteCompiler from "svelte/compiler";

const OUT_DIR = "dist";
fs.mkdirSync(OUT_DIR, { recursive: true });

const solidBabelPlugin = {
  name: "solid-jsx-bench",
  setup(build) {
    build.onLoad({ filter: /\.[jt]sx$/ }, async (args) => {
      const code = await fs.promises.readFile(args.path, "utf8");
      const out = await babel.transformAsync(code, {
        filename: args.path,
        presets: [["babel-preset-solid", { moduleName: path.resolve("renderers/solid.js"), generate: "universal" }]],
      });
      return { contents: out.code, loader: "js" };
    });
  },
};

const sveltePlugin = {
  name: "svelte-custom-bench",
  setup(build) {
    build.onLoad({ filter: /\.svelte$/ }, async (args) => {
      const code = await fs.promises.readFile(args.path, "utf8");
      const { js } = svelteCompiler.compile(code, {
        filename: args.path,
        generate: "client",
        dev: false,
        customElement: false,
        experimental: { customRenderer: true },
      });
      return { contents: js.code, loader: "js" };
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
  {
    fw: "svelte",
    entry: "benchmarks/apps/svelte/main.js",
    plugins: [sveltePlugin],
    conditions: ["browser", "default"],
    extra: {},
  },
  {
    fw: "vue",
    entry: "benchmarks/apps/vue/main.js",
    plugins: [],
    conditions: ["production", "browser", "default"],
    extra: {
      __VUE_OPTIONS_API__: "false",
      __VUE_PROD_DEVTOOLS__: "false",
      __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: "false",
    },
  },
  {
    fw: "react",
    entry: "benchmarks/apps/react/main.jsx",
    plugins: [],
    conditions: ["production", "browser", "default"],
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
    define: {
      "process.env.NODE_ENV": JSON.stringify("production"),
      ...t.extra,
    },
    plugins: t.plugins,
    logLevel: "info",
  });
}
