#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

import { buildApplication } from "./app-build.mjs";
import { launchProject, projectLock } from "./project-dev.mjs";

const USAGE = [
  "cavetto-app init <new-directory> --id=org.example.notes --name=Notes --sdk=<sdk.tgz>",
  "cavetto-app build [--profile=debug|release]",
  "cavetto-app dev [--web] [--no-watch] [--tls]",
].join("\n");

interface AppConfig {
  readonly id: string;
  readonly name: string;
  readonly version: number;
  readonly permissions: readonly string[];
  readonly resourceReview?: { readonly version: 1 };
}

function validateConfig(value: unknown): AppConfig {
  if (!value || typeof value !== "object" || Array.isArray(value)
    || Object.keys(value).some(key => !["id", "name", "version", "permissions", "resourceReview"].includes(key))) {
    throw new Error("cavetto.json requires id, name, version and permissions, with optional resourceReview");
  }
  if (!("id" in value) || typeof value.id !== "string" || value.id.length > 128
    || value.id.split(".").length < 2
    || value.id.split(".").some(segment => !/^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(segment))) {
    throw new Error("Expected a lowercase reverse-domain id of at most 128 characters, e.g. org.example.notes");
  }
  // Installation prompts display this untrusted name alongside the publisher
  // and permissions. Reject forced direction changes and additional lines,
  // while retaining natural RTL text and joined emoji with visible content.
  if (!("name" in value) || typeof value.name !== "string" || Array.from(value.name).length > 80
    || /^[\p{White_Space}\uFEFF\u200B-\u200D\u2060]*$/u.test(value.name)
    || /[\p{Cc}\p{Bidi_Control}\u2028\u2029\uD800-\uDFFF]/u.test(value.name)) {
    throw new Error("Expected 1-80 characters with visible content and no control, bidi or line separators");
  }
  if (!("version" in value) || typeof value.version !== "number" || !Number.isSafeInteger(value.version)
    || value.version < 1) {
    throw new Error("Expected version to be a positive safe integer");
  }
  if (!("permissions" in value) || !Array.isArray(value.permissions) || value.permissions.length > 4
    || new Set(value.permissions).size !== value.permissions.length
    || value.permissions.some(permission =>
      permission !== "storage.app" && permission !== "file.picker" && permission !== "notifications"
        && permission !== "clipboard")) {
    throw new Error('Expected unique permissions from "storage.app", "file.picker", "notifications" and "clipboard"');
  }
  const config = { id: value.id, name: value.name, version: value.version, permissions: value.permissions };
  if (!("resourceReview" in value)) return config;
  const review = value.resourceReview;
  if (!review || typeof review !== "object" || Array.isArray(review)
    || Object.keys(review).length !== 1 || !("version" in review) || review.version !== 1) {
    throw new Error("Expected resourceReview to contain only version: 1");
  }
  return { ...config, resourceReview: { version: 1 } };
}

function json(value: unknown): string {
  return JSON.stringify(value, null, 2) + "\n";
}

interface CreatedPath {
  path: string;
  dev: bigint;
  ino: bigint;
}

async function samePath(entry: CreatedPath, directory: boolean): Promise<boolean> {
  const now = await fs.lstat(entry.path, { bigint: true });
  return now.dev === entry.dev && now.ino === entry.ino &&
    (directory ? now.isDirectory() : now.isFile() && now.nlink === 1n);
}

async function createProject(directory: string, files: Record<string, Buffer>): Promise<void> {
  // Never acquire or clean up a directory that existed before this invocation.
  await fs.mkdir(directory);
  const directories: CreatedPath[] = [];
  const created: (CreatedPath & { bytes: Buffer; written: number })[] = [];
  try {
    for (const dir of [directory, path.join(directory, "src")]) {
      if (dir !== directory) await fs.mkdir(dir);
      const { dev, ino } = await fs.lstat(dir, { bigint: true });
      directories.push({ path: dir, dev, ino });
    }
    for (const [name, bytes] of Object.entries(files)) {
      const file = path.join(directory, name);
      const handle = await fs.open(file, "wx");
      try {
        const { dev, ino } = await handle.stat({ bigint: true });
        const entry = { path: file, dev, ino, bytes, written: 0 };
        created.push(entry);
        while (entry.written < bytes.length) {
          const offset = entry.written;
          const { bytesWritten } = await handle.write(bytes, offset, bytes.length - offset, offset);
          if (!bytesWritten) throw new Error("No progress writing " + name);
          entry.written += bytesWritten;
        }
      } catch (error) {
        await handle.close().catch(() => {});
        throw error;
      }
      await handle.close();
    }
  } catch (error) {
    // Preserve edits, replacements and unrelated files. An uncertain cleanup leaves
    // the path for manual inspection instead of recursively removing a project.
    let removed = false;
    for (const entry of created.reverse()) {
      try {
        for (const dir of directories) {
          if (!await samePath(dir, true)) throw new Error("Directory changed");
        }
        if (!await samePath(entry, false)) continue;
        const contents = await fs.readFile(entry.path);
        if (contents.equals(entry.bytes.subarray(0, entry.written)) && await samePath(entry, false)) {
          await fs.unlink(entry.path);
        }
      } catch {
        // The original failure stays authoritative. A nonempty directory is reported below.
      }
    }
    for (const dir of directories.reverse()) {
      try {
        if (!await samePath(dir, true)) break;
        await fs.rmdir(dir.path);
        if (dir.path === directory) removed = true;
      } catch {
        break;
      }
    }
    if (!removed) {
      const reason = error instanceof Error ? error.message : "Initialization failed";
      throw new Error(reason + ". Inspect the remaining project at " + directory, { cause: error });
    }
    throw error;
  }
}

async function init(args: readonly string[]): Promise<void> {
  const { values, positionals } = parseArgs({
    args,
    allowPositionals: true,
    options: { id: { type: "string" }, name: { type: "string" }, sdk: { type: "string" } },
  });
  const [directory] = positionals;
  if (!directory || positionals.length !== 1 || !values.sdk) throw new Error(USAGE);
  const config = validateConfig({ id: values.id, name: values.name, version: 1, permissions: ["storage.app"] });
  const archive = path.resolve(values.sdk);
  if (!archive.endsWith(".tgz") || !(await fs.stat(archive)).isFile()) throw new Error("Expected --sdk=<sdk.tgz>");
  const project = {
    name: config.id,
    private: true,
    type: "module",
    scripts: { typecheck: "tsc --noEmit", build: "cavetto-app build", dev: "cavetto-app dev" },
    dependencies: {
      "@cavetto/sdk": "file:" + path.relative(directory, archive).replaceAll("\\", "/"),
      "solid-js": "2.0.5",
    },
    devDependencies: { typescript: "7.0.2" },
  };
  const tsconfig = {
    compilerOptions: {
      strict: true, noEmit: true, noUncheckedIndexedAccess: true, exactOptionalPropertyTypes: true,
      target: "ES2022", lib: ["ES2023"], types: [], module: "ESNext", moduleResolution: "bundler",
      jsx: "react-jsx", jsxImportSource: "@cavetto/sdk", resolveJsonModule: true, verbatimModuleSyntax: true,
    },
    include: ["src"],
  };
  const template = await fs.readFile(new URL("./notes.tsx", import.meta.url));
  if (!template.length) throw new Error("Empty SDK project template");
  await createProject(directory, {
    "src/main.tsx": template,
    "cavetto.json": Buffer.from(json(config)),
    "tsconfig.json": Buffer.from(json(tsconfig)),
    ".gitignore": Buffer.from("node_modules/\ndist/\n.cavetto/\n"),
    "package.json": Buffer.from(json(project)),
  });
  console.log("Created " + directory + ". Run npm install and npm run build in the project directory.");
}

async function compile(args: readonly string[]): Promise<void> {
  const { values: { profile } } = parseArgs({
    args,
    options: { profile: { type: "string", default: "release" } },
  });
  if (profile !== "debug" && profile !== "release") throw new Error(USAGE);
  const unlock = await projectLock(process.cwd(), "build-" + profile, 120_000);
  try {
    const configBytes = await fs.readFile("cavetto.json");
    let value: unknown;
    try {
      value = JSON.parse(configBytes.toString("utf8"));
    } catch {
      throw new Error("Invalid JSON in cavetto.json");
    }
    const app = validateConfig(value);
    const compiler = path.join(path.dirname(fileURLToPath(import.meta.resolve("typescript/package.json"))), "bin/tsc");
    execFileSync(process.execPath, [compiler, "-p", "tsconfig.json", "--noEmit"], { stdio: "inherit" });
    await buildApplication({
      entry: "src/main.tsx",
      output: profile === "release" ? "dist/app.js" : "dist/app.debug.js",
      artifactId: app.id,
      framework: "solid",
      profile,
      app,
      configBytes,
    });
  } finally {
    unlock();
  }
}

async function dev(args: readonly string[]): Promise<void> {
  const { values } = parseArgs({
    args,
    options: {
      web: { type: "boolean", default: false },
      "no-watch": { type: "boolean", default: false },
      tls: { type: "boolean", default: false },
    },
  });
  const home = process.env.CAVETTO_DEV_HOME;
  if (!home || !path.isAbsolute(home)) {
    throw new Error("Set CAVETTO_DEV_HOME to the absolute path of the Cavetto development tools");
  }
  await launchProject({
    project: process.cwd(), binDir: path.join(home, "bin"), webRoot: home,
    web: values.web, noWatch: values["no-watch"], tls: values.tls,
  });
}

const [, , command, ...args] = process.argv;
try {
  if (command === "init") await init(args);
  else if (command === "build") await compile(args);
  else if (command === "dev") await dev(args);
  else if (command === "--help") console.log(USAGE);
  else throw new Error(USAGE);
} catch (error: unknown) {
  console.error("cavetto-app: " + (error instanceof Error ? error.message : "Command failed"));
  process.exitCode = 1;
}
