import fs from "node:fs/promises";
import path from "node:path";

function exportTargets(value, field, targets) {
  if (typeof value === "string") {
    if (!value.startsWith("./")) {
      throw new Error(`SDK package ${field} must use a package-relative ./ target: ${value}`);
    }
    targets.push([field, value]);
  } else if (value && typeof value === "object") {
    for (const [key, child] of Object.entries(value)) {
      exportTargets(child, `${field}[${JSON.stringify(key)}]`, targets);
    }
  }
}

async function isPackagedFile(root, target) {
  if (typeof target !== "string") return false;
  const parts = target.replace(/^\.\//, "").split("/");
  if (parts.length < 2 || parts[0] !== "dist" ||
      parts.some(part => !part || part === "." || part === ".." || /[\\:*?]/.test(part))) {
    return false;
  }
  const file = path.join(root, ...parts);
  try {
    const stat = await fs.lstat(file);
    return stat.isFile() && stat.size > 0 && await fs.realpath(file) === file;
  } catch (error) {
    if (error.code === "ENOENT" || error.code === "ENOTDIR") return false;
    throw error;
  }
}

export async function verifySdkPackage(packageDir) {
  const root = await fs.realpath(packageDir);
  const manifest = JSON.parse(await fs.readFile(path.join(root, "package.json"), "utf8"));
  if (!Array.isArray(manifest.files) || !manifest.files.includes("dist")) {
    throw new Error("SDK package files must include dist");
  }
  const targets = [];
  exportTargets(manifest.exports, "exports", targets);
  if (!targets.length) throw new Error("SDK package exports must declare entry points");
  targets.push(['bin["cavetto-app"]', manifest.bin?.["cavetto-app"]], ["Notes template", "dist/notes.tsx"]);
  for (const [field, target] of targets) {
    if (!await isPackagedFile(root, target)) {
      throw new Error(`SDK package ${field} must point to a nonempty file under dist/: ${String(target)}`);
    }
  }
}
