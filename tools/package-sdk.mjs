// This prepack hook runs directly in Node, before any TypeScript is built.
import { build } from "esbuild";
import { execFileSync } from "node:child_process";
import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { buildDefines, solidPlugin } from "./app-build.mjs";
import { verifySdkPackage } from "./sdk-package-contract.mjs";

process.chdir(fileURLToPath(new URL("../", import.meta.url)));
const output = "packages/cavetto-sdk/dist";
await fs.rm(output, { recursive: true, force: true });
execFileSync(process.execPath, ["node_modules/typescript/bin/tsc", "-p", "packages/cavetto-sdk/tsconfig.json"], {
  stdio: "inherit",
});
await fs.copyFile("renderers/jsx-runtime.d.ts", path.join(output, "types/jsx-runtime.d.ts"));
await fs.rm(path.join(output, "types/renderers"), { recursive: true, force: true });

// Split entries together so every import uses one Scene, one renderer and one Solid runtime.
for (const mode of ["debug", "release"]) {
  const release = mode === "release";
  await build({
    absWorkingDir: process.cwd(),
    entryPoints: {
      index: "packages/cavetto-sdk/src/index.ts",
      ui: "packages/ui-kit/solid/index.js",
      tokens: "packages/ui-kit/tokens.js",
      renderer: "renderers/solid.js",
    },
    outdir: path.join(output, mode),
    target: "es2020",
    bundle: true,
    splitting: true,
    format: "esm",
    packages: "external",
    platform: "neutral",
    minifySyntax: release,
    sourcemap: release ? false : "inline",
    define: buildDefines(release),
    plugins: [solidPlugin(release)],
  });
}

const cli = path.join(output, "cli.mjs");
await build({
  absWorkingDir: process.cwd(),
  entryPoints: ["tools/cavetto-app.ts"],
  outfile: cli,
  bundle: true,
  format: "esm",
  platform: "node",
  target: "node22",
  packages: "external",
});
await fs.chmod(cli, 0o755);
await fs.copyFile("tools/templates/notes.tsx", path.join(output, "notes.tsx"));
await verifySdkPackage("packages/cavetto-sdk");
