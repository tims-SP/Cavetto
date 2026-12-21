import {build} from "esbuild";
import babel from "@babel/core";
import fs from "node:fs/promises";
import path from "node:path";
import {createHash} from "node:crypto";
import {createComptime, isMacroFile} from "./comptime.mjs";

const args = process.argv.slice(2);
const profileArg = args.find((a) => a.startsWith("--profile="))?.split("=")[1] || "release";
const targetArg = args.find((a) => a.startsWith("--target="))?.split("=")[1] || null;
const nodeFlag = args.find(arg => arg === "--node-compat" || arg.startsWith("--node-compat="));
const nodeTargets = nodeFlag?.includes("=") ? new Set(nodeFlag.slice(14).split(",")) : null;
const includeDemos = args.includes("--all");
const isRelease = profileArg === "release";
const solidPlugin={
  name:"solid-universal-jsx",
  setup(build){
    let compileComptime;
    // One cache per build, including esbuild rebuilds.
    build.onStart(() => { compileComptime = createComptime(); });
    build.onLoad({filter:/\.(?:[cm]?[jt]s|[jt]sx)$/},async({path:file})=>{
      const jsx = /\.[jt]sx$/.test(file);
      const dependency = file.split(path.sep).includes("node_modules");
      if (dependency && !jsx) return;
      if (!dependency && (isMacroFile(file) || ["tools/define-macro.ts", "tools/constant-data.mjs"].some(helper => file === path.resolve(helper)))) {
        throw new Error(`Build-only macro module reached runtime bundle: ${file}`);
      }
      const source=await fs.readFile(file,"utf8");
      const macro = dependency ? null : await compileComptime(source, file, !isRelease);
      if (!jsx) {
        if (!macro) return;
        const map = macro.map ? "\n//# sourceMappingURL=data:application/json;base64," +
          Buffer.from(JSON.stringify(macro.map)).toString("base64") : "";
        return {contents:macro.code + map,loader:/\.[cm]?ts$/.test(file)?"ts":"js",
          resolveDir:path.dirname(file),watchFiles:macro.watchFiles};
      }
      const solidRoot = path.resolve("apps/solid");
      let moduleName = "./solid-renderer.js";
      if (!file.startsWith(solidRoot + path.sep)) {
        let rel = path.relative(path.dirname(file), path.resolve("renderers/solid.js")).replace(/\\/g, "/");
        if (!rel.startsWith(".")) rel = "./" + rel;
        moduleName = rel;
      }
      const compiled=await babel.transformAsync(macro?.code ?? source,{
        ...(macro?.map ? {inputSourceMap:macro.map} : {}),
        filename:file,
        sourceFileName:path.basename(file),
        sourceMaps:!isRelease,
        babelrc:false,configFile:false,
        plugins:[
          ["@babel/plugin-transform-typescript",{isTSX:true,allExtensions:true,allowDeclareFields:true}],
          ["@solidjs/babel-plugin",{generate:"universal",moduleName,dev:!isRelease,builtIns:["For","Show","Switch","Match","Repeat"]}]
        ]
      });
      let code = compiled.code;
      if(!isRelease && compiled.map){
        const b64 = Buffer.from(JSON.stringify(compiled.map)).toString("base64");
        code += `\n//# sourceMappingURL=data:application/json;base64,${b64}\n`;
      }
      return {contents:code,loader:"js",resolveDir:path.dirname(file),...(macro ? {watchFiles:macro.watchFiles} : {})};
    });
  }
};

const baselineTargets = [
  ["solid", "apps/solid/main.tsx", [solidPlugin]],
];
const demoTargets = [
  ...["shell", "shell-deck", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video"].map(name =>
    [name, `apps/foundation/${name}.tsx`, [solidPlugin]]),
  ["settings-solid", "apps/settings-solid/main.tsx", [solidPlugin]],
  ["settings-redux", "apps/settings-redux/main.tsx", [solidPlugin]],
  ["uikit-showcase", "apps/uikit-showcase/main.tsx", [solidPlugin]],
];

// Keep the integration fixture outside the default application list.
const testTargets = [
  ["node-smoke", "tests/node/application.ts", []],
  ["comptime-smoke", "tests/comptime/positive/main.tsx", [solidPlugin]],
  ["comptime-bad-ts", "tests/comptime/negative/dynamic.ts", [solidPlugin]],
  ["comptime-bad-tsx", "tests/comptime/negative/dynamic.tsx", [solidPlugin]],
  ["comptime-bad-forged", "tests/comptime/negative/forged.ts", [solidPlugin]],
  ["comptime-bad-mutated", "tests/comptime/negative/mutated.tsx", [solidPlugin]],
  ["comptime-bad-cross-forged", "tests/comptime/negative/cross-forged.ts", [solidPlugin]],
  ["comptime-bad-cross-mutated", "tests/comptime/negative/cross-mutated.tsx", [solidPlugin]],
  ["comptime-bad-direct-helper", "tests/comptime/negative/direct-helper.ts", [solidPlugin]],
];
let selected = baselineTargets;
if (targetArg) {
  selected = [...baselineTargets, ...demoTargets, ...testTargets].filter(([n]) => n === targetArg);
  if (!selected.length) throw new Error(`Unknown build target '${targetArg}'`);
} else if (includeDemos) {
  selected = [...baselineTargets, ...demoTargets];
}

if (nodeTargets) {
  for (const name of nodeTargets) {
    if (!selected.some(([id]) => id === name)) throw new Error("Unknown or unselected Node target: " + name);
  }
}
if (targetArg === "node-smoke" && !nodeFlag) throw new Error("node-smoke requires --node-compat");
const compat = nodeFlag ? (await import("./node-compat/build.cjs")).default : null;
const webNode = process.env.CAVETTO_NODE_WEB === "1";
if (compat) await compat.buildBootstrap(webNode);
const workerEntries = args.filter(arg => arg.startsWith("--node-worker=")).map(arg => arg.slice(14));
if (targetArg === "node-smoke") workerEntries.push("./tests/node/calculator.ts");
if (workerEntries.length && (webNode || !compat || (nodeTargets?.size ?? selected.length) !== 1)) {
  throw new Error("Workers require exactly one native Node application");
}
const loaderFlags=args.filter(arg=>arg==="--node-loader"||arg.startsWith("--node-loader="));
if(loaderFlags.some(arg=>!arg.startsWith("--node-loader=./"))) {
  throw new Error("Expected --node-loader=./path flag");
}
if(loaderFlags.length && (webNode || !compat || (nodeTargets?.size ?? selected.length)!==1)){
  throw new Error("Loader hooks require exactly one native Node application");
}
const loader=loaderFlags.length
  ? await (await import("./node-compat/loader-build.cjs")).default.loaderBuild(loaderFlags.map(arg=>arg.slice(14)))
  : null;
const workers = Object.assign(Object.create(null),loader?.workers);
for (const entry of workerEntries) {
  if (!entry.startsWith("./") || Object.hasOwn(workers, entry)) throw new Error("Expected a unique ./worker path");
  workers[entry] = await compat.workerSource(entry);
}
const workerBanner = Object.keys(workers).length ? {js: "// cavetto-workers " + JSON.stringify(workers)
  .replaceAll("\u2028", "\\u2028").replaceAll("\u2029", "\\u2029")} : {};
const mainFlags = args.filter(arg => arg === "--node-main" || arg.startsWith("--node-main="));
if (mainFlags.some(arg => !arg.startsWith("--node-main=./"))) {
  throw new Error("Expected --node-main=./path flag");
}
const mainEntries = mainFlags.map(arg => arg.slice(12));
if (mainEntries.length && (webNode || !compat || (nodeTargets?.size ?? selected.length) !== 1)) {
  throw new Error("Node main entries require exactly one native Node application");
}
const mainBannerText = mainEntries.length ? await compat.mainBanner(mainEntries,loader?.factoryPlugin) : "";
const banner = workerBanner.js && mainBannerText
  ? {js: workerBanner.js + "\n" + mainBannerText}
  : mainBannerText ? {js: mainBannerText} : workerBanner;
await fs.mkdir("dist",{recursive:true});
for(const [name,entry,plugins] of selected){
 const enableNode = Boolean(compat && (!nodeTargets || nodeTargets.has(name)));
 const outFile = !isRelease && !targetArg ? `dist/${name}.${profileArg}.js` : targetArg && !isRelease ? `dist/${name}.${profileArg}.js` : `dist/${name}.js`;
 const res = await build({absWorkingDir:process.cwd(),entryPoints:[entry],outfile:outFile,
   banner: enableNode ? banner : {}, bundle:true,format:"iife",platform:"neutral",target:"es2020",minify:isRelease,
   sourcemap:isRelease ? false : "inline",
   metafile:true,
   define:{
     "process.env.NODE_ENV":JSON.stringify(isRelease ? "production" : "development"),
   },
   conditions:isRelease ? ["browser","module","default"] : ["development","browser","module","default"],
   plugins: enableNode ? [...plugins, ...(loader?[loader.plugin]:[]), webNode ? compat.webApp : compat.app] : plugins,logLevel:"info"});
 const bundleBytes = await fs.readFile(outFile);
 const bundleText = bundleBytes.toString("utf8");
 const artifactDigest = createHash("sha256").update(bundleBytes).digest("hex");
 let sourcemapFile = null;
 let sourcemapDigest = null;
 if (!isRelease) {
   const marker = "sourceMappingURL=data:application/json;base64,";
   const idx = bundleText.lastIndexOf(marker);
   if (idx !== -1) {
     const b64 = bundleText.slice(idx + marker.length).split(/\r?\n/)[0].trim();
     const mapJson = Buffer.from(b64, "base64").toString("utf8");
     sourcemapFile = `${path.basename(outFile)}.map`;
     await fs.writeFile(`${outFile}.map`, mapJson, "utf8");
     sourcemapDigest = createHash("sha256").update(mapJson).digest("hex");
   }
 }
 const modules = Object.entries(res.metafile?.inputs || {}).map(([modPath, info]) => ({
   module_id: modPath,
   digest: createHash("sha256").update(`${modPath}:${info.bytes}`).digest("hex"),
   hmr_accepted: modPath.startsWith("apps/") || modPath.startsWith("packages/"),
   state_policy: "preserve",
 }));
 const manifest = {
   artifact_id: `${name}:${profileArg}`,
   artifact_digest: artifactDigest,
   code_revision: `rev-${artifactDigest.slice(0, 12)}`,
   framework: name.replace(/^settings-/, ""),
   build_profile: profileArg,
   artifact_format: "source_js",
   ...(enableNode ? {node_compat: true} : {}),
   sourcemap_file: sourcemapFile,
   sourcemap_digest: isRelease ? null : (sourcemapDigest || artifactDigest),
   modules,
 };
 await fs.writeFile(`${outFile}.manifest.json`, JSON.stringify(manifest, null, 2) + "\n", "utf8");
}

await build({
  entryPoints: ["packages/cavetto-test-sdk/src/index.ts"],
  outfile: "packages/cavetto-test-sdk/index.mjs",
  bundle: false,
  format: "esm",
  platform: "node",
  target: "node22",
  logLevel: "silent",
});
