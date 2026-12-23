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
  // A new directory is the ownership boundary. Never merge into an existing project.
  await fs.mkdir(directory);
  await fs.mkdir(path.join(directory, "src"));
  await fs.copyFile(new URL("./notes.tsx", import.meta.url), path.join(directory, "src/main.tsx"), fs.constants.COPYFILE_EXCL);
  for (const [file, contents] of Object.entries({
    "package.json": json(project),
    "cavetto.json": json(config),
    "tsconfig.json": json(tsconfig),
    ".gitignore": "node_modules/\ndist/\n.cavetto/\n",
  })) {
    await fs.writeFile(path.join(directory, file), contents, { flag: "wx" });
  }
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
