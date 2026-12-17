import {build} from "esbuild";
import babel from "@babel/core";
import fs from "node:fs/promises";
import path from "node:path";
import {createHash} from "node:crypto";

const args = process.argv.slice(2);
const profileArg = args.find((a) => a.startsWith("--profile="))?.split("=")[1] || "release";
const targetArg = args.find((a) => a.startsWith("--target="))?.split("=")[1] || null;
const includeDemos = args.includes("--all");
const isRelease = profileArg === "release";
const solidPlugin={
  name:"solid-universal-jsx",
  setup(build){
    build.onLoad({filter:/\.(jsx|tsx)$/},async({path:file})=>{
      const source=await fs.readFile(file,"utf8");
      const solidRoot = path.resolve("apps/solid");
      let moduleName = "./solid-renderer.js";
      if (!file.startsWith(solidRoot + path.sep)) {
        let rel = path.relative(path.dirname(file), path.resolve("renderers/solid.js")).replace(/\\/g, "/");
        if (!rel.startsWith(".")) rel = "./" + rel;
        moduleName = rel;
      }
      const compiled=await babel.transformAsync(source,{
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
      return {contents:code,loader:"js",resolveDir:path.dirname(file)};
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

let selected = baselineTargets;
if (targetArg) {
  selected = [...baselineTargets, ...demoTargets].filter(([n]) => n === targetArg);
  if (!selected.length) throw new Error(`Unknown build target '${targetArg}'`);
} else if (includeDemos) {
  selected = [...baselineTargets, ...demoTargets];
}

await fs.mkdir("dist",{recursive:true});
for(const [name,entry,plugins] of selected){
 const outFile = !isRelease && !targetArg ? `dist/${name}.${profileArg}.js` : targetArg && !isRelease ? `dist/${name}.${profileArg}.js` : `dist/${name}.js`;
 const res = await build({absWorkingDir:process.cwd(),entryPoints:[entry],outfile:outFile,
   bundle:true,format:"iife",platform:"neutral",target:"es2020",minify:isRelease,
   sourcemap:isRelease ? false : "inline",
   metafile:true,
   define:{
     "process.env.NODE_ENV":JSON.stringify(isRelease ? "production" : "development"),
   },
   conditions:isRelease ? ["browser","module","default"] : ["development","browser","module","default"],
   plugins,logLevel:"info"});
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
