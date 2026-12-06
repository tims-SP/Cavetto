import {build} from "esbuild";
import {compile} from "svelte/compiler";
import babel from "@babel/core";
import fs from "node:fs/promises";
import path from "node:path";

const args = process.argv.slice(2);
const profileArg = args.find((a) => a.startsWith("--profile="))?.split("=")[1] || "release";
const targetArg = args.find((a) => a.startsWith("--target="))?.split("=")[1] || null;
const includeDemos = args.includes("--all");
const isRelease = profileArg === "release";

const sveltePlugin={
  name:"svelte-custom-renderer",
  setup(build){
    build.onLoad({filter:/\.svelte$/},async({path:file})=>{
      const source=await fs.readFile(file,"utf8");
      const result=compile(source,{
        filename:file,generate:"client",dev:!isRelease,css:"external",
        experimental:{customRenderer:true}
      });
      return {contents:result.js.code,loader:"js",resolveDir:path.dirname(file)};
    });
  }
};
const solidPlugin={
  name:"solid-universal-jsx",
  setup(build){
    build.onLoad({filter:/\.jsx$/},async({path:file})=>{
      const source=await fs.readFile(file,"utf8");
      const solidRoot = path.resolve("apps/solid");
      let moduleName = "./solid-renderer.js";
      if (!file.startsWith(solidRoot + path.sep)) {
        let rel = path.relative(path.dirname(file), path.resolve("renderers/solid.js")).replace(/\\/g, "/");
        if (!rel.startsWith(".")) rel = "./" + rel;
        moduleName = rel;
      }
      const compiled=await babel.transformAsync(source,{
        filename:file,babelrc:false,configFile:false,
        presets:[["babel-preset-solid",{generate:"universal",moduleName}]]
      });
      return {contents:compiled.code,loader:"js",resolveDir:path.dirname(file)};
    });
  }
};

const baselineTargets = [
  ["svelte", "apps/svelte/main.js", [sveltePlugin]],
  ["solid", "apps/solid/main.jsx", [solidPlugin]],
  ["vue", "apps/vue/main.js", []],
  ["react", "apps/react/main.jsx", []],
];
const demoTargets = [
  ["settings-solid", "apps/settings-solid/main.jsx", [solidPlugin]],
  ["settings-svelte", "apps/settings-svelte/main.js", [sveltePlugin]],
  ["settings-vue", "apps/settings-vue/main.js", []],
  ["settings-react", "apps/settings-react/main.jsx", []],
  ["uikit-showcase", "apps/uikit-showcase/main.jsx", [solidPlugin]],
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
 await build({absWorkingDir:process.cwd(),entryPoints:[entry],outfile:outFile,
   bundle:true,format:"iife",platform:"neutral",target:"es2020",minify:isRelease,
   sourcemap:isRelease ? false : "inline",
   define:{
     "process.env.NODE_ENV":JSON.stringify(isRelease ? "production" : "development"),
     "__VUE_OPTIONS_API__":"true",
     "__VUE_PROD_DEVTOOLS__":"false",
     "__VUE_PROD_HYDRATION_MISMATCH_DETAILS__":"false",
   },
   conditions:["svelte-custom-renderer","browser","module"],
   plugins,logLevel:"info"});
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
