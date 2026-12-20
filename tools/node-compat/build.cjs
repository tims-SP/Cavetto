const esbuild=require('esbuild'),path=require('node:path'),fs=require('node:fs');
const here=__dirname;
const codecBudgets=require('./codec-budget-plugin.cjs');
const registry=require('./builtin-registry.json');
const pure=registry.pure;
const reference=require('../../docs/evidence/node-api-reference-v24.24.0.json');
const referenceExports=Object.create(null);
for(const [rawId,info] of Object.entries(reference.modules)){
  const keys=Object.keys(info.exports).filter(key=>key!=='default');
  referenceExports[rawId]=keys;
}
function exportName(key){
  return /^[A-Za-z_$][A-Za-z0-9_$]*$/.test(key)&&key!=='default'?key:undefined;
}
function esmWrapper(id){
  const keys=referenceExports[id]??[];
  const lines=['const __cavettoModule = globalThis.__cavettoNodeModules['+JSON.stringify(id)+'];','export default __cavettoModule;'];
  const locals=[];
  for(const key of keys){
    const local='__esm'+locals.length;
    lines.push('let '+local+';');
    locals.push([local,key]);
  }
  for(const [local,key] of locals){
    const name=exportName(key);
    lines.push('export { '+local+' as '+(name??JSON.stringify(key))+' };');
  }
  lines.push('function refresh(){');
  for(const [local,key] of locals)lines.push('  '+local+' = __cavettoModule['+JSON.stringify(key)+'];');
  lines.push('}');
  lines.push('refresh();');
  lines.push('globalThis.__cavettoRegisterBuiltinESM(refresh);');
  return lines.join('\n');
}
/** @type {import('esbuild').BuildOptions} */
const base={absWorkingDir:here,bundle:true,format:'iife',target:'es2022',platform:'browser',logLevel:'warning'};
function makeBoot(web) {
  return {
    name: "shared-pure-modules",
    setup(build) {
      if (web) {
        build.onResolve({filter: /^\.\/bridge\.cjs$/}, args => {
          if (path.basename(args.importer) === "crypto.cjs") {
            return {path: path.join(here, "web-crypto-bridge.cjs")};
          }
        });
      } else {
        build.onResolve({filter: /^(http|https|zlib)$/}, args => {
          if (!args.importer.endsWith("/node-fetch/lib/index.js")) return;
          return {path:path.join(here,args.path==="zlib"?"zlib-native.cjs":args.path+".cjs")};
        });
        // Only the pinned Node stream module sees these internal bindings.
        const utf8=path.join(here,"vendor/node/fast-utf8-stream.js");
        build.onLoad({filter:/fast-utf8-stream[.]js$/}, args => {
          if(args.path!==utf8)return;
          const notice=fs.readFileSync(path.join(here,"vendor/node/LICENSE"),"utf8");
          const source="/*! "+notice+" */\n"+fs.readFileSync(utf8,"utf8");
          return {contents:source.replace("'use strict';",`'use strict';
            const {primordials}=require("../../utf8-stream.ts");`),loader:"js"};
        });
        build.onResolve({filter:/^(?:internal\/|fs$|timers$)/}, args=>{
          if(args.importer!==utf8)return;
          if(args.path==="fs"||args.path==="timers")return {path:path.join(here,args.path+".cjs")};
          if(["internal/util","internal/util/types","internal/errors","internal/validators"].includes(args.path)){
            return {path:path.join(here,"utf8-stream.ts")};
          }
        });
        build.onResolve({filter: /^node:http$/}, () => ({path: path.join(here, "http.cjs")}));
      }
      build.onResolve({filter: /^(?:node:)?[a-z_-]+(?:\/promises)?\/?$/}, args => {
        const id = args.path.replace(/^node:/, "").replace(/\/$/, "");
        if (id === "events") return {path: path.join(here, "event-emitter.cjs")};
        if (id === "process") return {path: path.join(here, web ? "pure-process.cjs" : "process.cjs")};
        if (Object.hasOwn(pure, id)) return {path: path.join(here, "node_modules", pure[id])};
      });
    },
  };
}
const nativeOnly = new Set(["fs", "fs/promises", "constants", "net", "tls", "http", "https", "http2",
  "dns", "dns/promises", "timers", "timers/promises", "dgram", "node:sqlite", "worker_threads", "child_process", "cluster", "repl", "wasi"]);
const names = new Set(registry.registered);
const webNames = new Set(registry.registered.filter(id => !nativeOnly.has(id)));
// Share a single table per application realm. Prefix-only modules such as
// node:sqlite must never shadow an npm package of the same bare name.
function resolver(available) { return {
  name: "one-node-module-instance",
  setup(build) {
    build.onResolve({filter: /^(node:|[a-z_])/}, args => {
      const id = args.path;
      const key = names.has(id) ? id : id.replace(/^node:/, "");
      if (available.has(key) && !id.startsWith("node:node:")) {
        const esm=args.kind==='import-statement'||args.kind==='dynamic-import';
        return {path: key, namespace: "core", suffix: esm ? '?esm' : ''};
      }
      if (id.startsWith("node:") || names.has(key)) return {errors: [{text: "Unsupported builtin " + id}]};
    });
    build.onLoad({filter: /.*/, namespace: "core"}, args => {
      const esm=args.suffix==='?esm';
      return {
        contents: esm ? esmWrapper(args.path) : "module.exports = globalThis.__cavettoNodeModules[" + JSON.stringify(args.path) + "];",
        loader: "js",
      };
    });
  },
}; }
const app = resolver(names);
const webApp = resolver(webNames);

async function buildBootstrap(web = false) {
  fs.mkdirSync(path.join(here, "dist"), {recursive: true});
  await esbuild.build({...base, entryPoints: ["bootstrap.cjs"], outfile: web ? "dist/bootstrap-web.js" : "dist/bootstrap.js",
    define: {__CAVETTO_WEB__: String(web), __CAVETTO_BUILTINS__: JSON.stringify([...(web ? webNames : names)])},
    plugins: [codecBudgets, makeBoot(web)], minify: true, legalComments:"eof"});
}
// Worker inputs are compiled separately and covered by the parent bundle digest.
// They run in isolated SpiderMonkey realms without ambient host callbacks.
/** @param {string} entry
 * @param {{plugins?: import('esbuild').Plugin[], define?: Record<string,string>, after?: string}} options
 */
async function workerSource(entry, {plugins = [], define = {}, after = ""} = {}) {
  const workerPort = {name: "worker-port", setup(build) {
    build.onResolve({filter: /^node:sqlite$/}, () => ({path: path.join(here, "sqlite.ts")}));
    build.onResolve({filter: /^\.\/bridge\.cjs$/}, args => {
      if (args.importer === path.join(here, "sqlite.ts")) return {path: path.join(here, "worker-sqlite-provider.ts")};
    });
    build.onResolve({filter: /^(node:)?crypto$/}, () => ({path: path.join(here, "crypto.cjs")}));
    build.onResolve({filter: /^(node:)?child_process$/}, () => ({path: path.join(here, "command-sync.ts")}));
    build.onResolve({filter: /^\.\/command-provider\.ts$/}, () => ({path: path.join(here, "worker-command-provider.ts")}));
    build.onResolve({filter: /^(node:)?net$/}, () => ({path: path.join(here, "worker-net.ts")}));
    build.onResolve({filter: /^(node:)?worker_threads$/}, () => ({path: path.join(here, "child-port.ts")}));
  }};
  const start = `
    globalThis.process=require('./pure-process.cjs');
    globalThis.Buffer=require('buffer').Buffer;
    globalThis.crypto=require('crypto').webcrypto;
    const util=Object.assign(require("util"),require("./handled-promise.ts"),{getCallSites:require("./call-sites.ts").getCallSites});
    require('worker_threads');
    require('./worker-sqlite-provider.ts');
    process.getBuiltinModule=id=>{
      if(typeof id!=="string")throw Object.assign(new TypeError('Expected a string module id'),{code:"ERR_INVALID_ARG_TYPE"});
      if(id==="node:sqlite")return require('node:sqlite');
      switch(id.replace(/^node:/,"")){
        case "worker_threads":return require("worker_threads");
        case "util":case "sys":return util;
        case "process":return process;
        case "crypto":return require("crypto");
        case "buffer":return require("buffer");
        case "events":return require("events");
      }
    };
    require("./worker-exit.ts").runEntry(()=>require(${JSON.stringify(path.resolve(entry))}));
    ${after}
  `;
  const result = await esbuild.build({...base, stdin:{contents:start,resolveDir:here},
    define:{__CAVETTO_WEB__:"false",__CAVETTO_CHILD__:"true",...define},
    plugins: [workerPort,...plugins,makeBoot(true)], minify: true, write: false,
    banner: {js: "globalThis.__cavettoThreadStart = input => { globalThis.__cavettoThreadInput = input;"},
    footer: {js: "};"}});
  return result.outputFiles[0].text;
}
// Literal Worker inputs are discovered at build time. An interpolated template
// or a variable cannot add code to the application's immutable worker table.
async function literalWorkerEntries(entry, text) {
  const entries=Object.create(null);
  if(!/\bnew\s+Worker\s*\(/.test(text)||!text.includes("eval"))return entries;
  const babel=require("@babel/core");
  const ast=babel.parseSync(text,{filename:entry,babelrc:false,configFile:false,sourceType:"unambiguous"});
  const literals=new Set();
  babel.traverse(ast,{NewExpression({node}) {
    if(node.callee.type!=="Identifier"||node.callee.name!=="Worker")return;
    const [body,options]=node.arguments;
    if(options?.type!=="ObjectExpression"||!options.properties.some(p=>
      p.type==="ObjectProperty"&&!p.computed&&(p.key.name??p.key.value)==="eval"&&
      p.value.type==="BooleanLiteral"&&p.value.value===true))return;
    if(body?.type==="StringLiteral")literals.add(body.value);
    if(body?.type==="TemplateLiteral"&&!body.expressions.length)literals.add(body.quasis[0].value.cooked);
  }});
  for(const body of literals){
    const filename=path.resolve(entry)+".inline-worker.cjs";
    const literal={name:"worker-literal",setup(build){
      build.onResolve({filter:/[.]inline-worker[.]cjs$/},args=>args.path===filename?{path:filename}:undefined);
      build.onLoad({filter:/[.]inline-worker[.]cjs$/},args=>args.path===filename?
        {contents:body,loader:"js",resolveDir:path.dirname(filename)}:undefined);
    }};
    entries["[worker eval]\n"+body]=await workerSource(filename,{plugins:[literal]});
  }
  return entries;
}
module.exports = {base, app, webApp, buildBootstrap, workerSource,literalWorkerEntries};
if (require.main === module) (async () => {
  await buildBootstrap(process.argv.includes("--web"));
  if (process.argv.includes("--bootstrap-only")) return;
  await esbuild.build({...base, entryPoints: ['driver.cjs','pool.cjs','p0-smoke.cjs','fs-handles-smoke.cjs','api-inventory.cjs','r5-express.cjs','r5-koa.cjs','r5-fastify.cjs','r5-ws.cjs','r6-crypto.cjs','r6-context.cjs','r6-api-inventory.cjs','r7-asym.cjs','r81-cipher.cjs','r82-rsa.cjs','r83-ecdh.cjs','r84-scrypt-hkdf.cjs','r85-encrypted-keys.cjs', "portable-smoke.ts"],
    outdir: "dist", plugins: [app], minify: false});
  await buildBootstrap(true);
  await esbuild.build({...base, entryPoints: ["web.cjs"], outfile: "dist/web.js",
    plugins: [webApp], minify: true});
  console.log("bundled", fs.statSync(path.join(here, "dist/bootstrap.js")).size,
    fs.statSync(path.join(here, "dist/driver.js")).size);
})().catch(error => {console.error(error); process.exitCode = 1;});
