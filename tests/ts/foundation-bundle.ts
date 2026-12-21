// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";

const compiled = new Set<string>();

/** Only npm's pretest:ts prepares all bundles before the test process starts.
 * Standalone tests must build from this checkout even when dist already exists.
 */
export function debugBundle(name: string) {
  if (!/^[a-z0-9-]+$/.test(name)) throw new Error("Invalid Foundation target");
  const file = `dist/${name}.debug.js`;
  const prebuilt = process.env.npm_lifecycle_event === "test:ts"
    && process.env.npm_config_ignore_scripts !== "true" && existsSync(file);
  if (!prebuilt && !compiled.has(name)) {
    execFileSync(process.execPath, ["tools/build.mjs", "--target=" + name, "--profile=debug"]);
    compiled.add(name);
  }
  return { file, source: readFileSync(file, "utf8") };
}
