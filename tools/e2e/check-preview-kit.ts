// Run before the no-Web-Locks UIKit → Settings Preview scenario. No server required.
import { createHash } from "node:crypto";
import { lstatSync, readFileSync } from "node:fs";
import { join } from "node:path";

const root = process.argv[2] ?? ".";
const errors: string[] = [];

function asset(name: string): Buffer | undefined {
  const path = join(root, "dist", name);
  try {
    if (!lstatSync(path).isFile()) throw Error();
    const bytes = readFileSync(path);
    if (bytes.length > 0) return bytes;
    errors.push(`empty: dist/${name}`);
  } catch (error) {
    const reason = (error as NodeJS.ErrnoException).code === "ENOENT" ? "missing" : "not a readable file";
    errors.push(`${reason}: dist/${name}`);
  }
}

for (const role of ["uikit-showcase", "settings-solid"]) {
  const js = role + ".debug.js";
  const source = asset(js);
  const map = asset(js + ".map");
  const name = js + ".manifest.json";
  const manifest = asset(name);
  if (!manifest) continue;
  try {
    const info = JSON.parse(manifest.toString("utf8"));
    if (info.artifact_id !== role + ":debug" || info.build_profile !== "debug" ||
        info.artifact_format !== "source_js" || info.sourcemap_file !== js + ".map") {
      errors.push(`wrong debug identity or source map: dist/${name}`);
    }
    if (source && createHash("sha256").update(source).digest("hex") !== info.artifact_digest) {
      errors.push(`digest mismatch: dist/${js}`);
    }
    if (map && createHash("sha256").update(map).digest("hex") !== info.sourcemap_digest) {
      errors.push(`digest mismatch: dist/${js}.map`);
    }
  } catch {
    errors.push(`invalid manifest: dist/${name}`);
  }
}

if (errors.length) {
  console.error(errors.join("\n"));
  console.error("Rebuild with node tools/build.mjs --all --profile=debug and copy the matching debug assets.");
  process.exitCode = 1;
} else {
  console.log("PASS Preview debug assets: uikit-showcase, settings-solid");
}
