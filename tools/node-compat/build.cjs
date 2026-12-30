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
// The browser host has no socket provider. Keep these local interfaces explicit
// so both CJS and named ESM imports expose only the implemented operations.
const webExports={
  worker_threads:["MessageChannel","MessagePort","receiveMessageOnPort","BroadcastChannel",
    "isMainThread","isInternalThread","threadName","threadId","workerData","parentPort","resourceLimits","locks",
    "getEnvironmentData","setEnvironmentData","markAsUntransferable","isMarkedAsUntransferable","markAsUncloneable"],
  http:["METHODS","STATUS_CODES","maxHeaderSize","validateHeaderName","validateHeaderValue","isValidHeaderName","isValidHeaderValue"],
  http2:["constants","sensitiveHeaders","getDefaultSettings","getPackedSettings","getUnpackedSettings"],
  tls:["checkServerIdentity","convertALPNProtocols"],
  net:["isIP","isIPv4","isIPv6","BlockList","SocketAddress"],
};
function esmWrapper(id, web){
  const keys=web && Object.hasOwn(webExports,id) ? webExports[id] : referenceExports[id]??[];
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
      // Match Node's slashed protocols in the pinned URL parser and resolver.
      const urlModule=fs.realpathSync(path.join(here,"node_modules",pure.url));
      build.onLoad({filter:/url[.]js$/},args=>{
        if(fs.realpathSync(args.path)!==urlModule)return;
        const contents=fs.readFileSync(urlModule,"utf8");
        const marker="slashedProtocol = {\n    http: true,";
        if(contents.split(marker).length!==2) throw Error("Unexpected url slashedProtocol table");
        return {contents:contents.replace(marker,"slashedProtocol = {\n    ws: true,\n    wss: true,\n    'ws:': true,\n    'wss:': true,\n    http: true,"),loader:"js"};
      });
      // The pinned util fallback enumerates properties after user code starts.
      const utilModule=fs.realpathSync(path.join(here,"node_modules",pure.util));
      build.onLoad({filter:/util[.]js$/},args=>{
        if(fs.realpathSync(args.path)!==utilModule)return;
        let contents=fs.readFileSync(utilModule,"utf8");
        // Streams and user-defined custom promisifiers share Node's global symbol.
        const marker="Symbol('util.promisify.custom')";
        if(contents.split(marker).length!==2) throw Error("Unexpected util.promisify symbol");
        contents=contents.replace(marker,"Symbol.for('nodejs.util.promisify.custom')");
        if(contents.split("Object.keys(").length!==4) throw Error("Unexpected util Object.keys count");
        contents="const utilObjectKeys=Object.keys;\n"+contents.replaceAll("Object.keys(","utilObjectKeys(");
        return {contents,loader:"js"};
      });
      // Public assertion errors expose function and constructor names even
      // when the rest of the bootstrap is minified.
      require("./stream-sources.cjs")(build);
      const assertionModule=require.resolve("assert/");
      build.onLoad({filter:/assert[.]js$/},args=>{
        if (fs.realpathSync(args.path)!==assertionModule) return;
        return {contents:esbuild.transformSync(fs.readFileSync(args.path,"utf8"),
          {keepNames:true,loader:"js",legalComments:"inline"}).code,loader:"js"};
      });
      // The pinned assert comparator overwrites an active path entry when
      // only one side repeats. Keep the pair for the lifetime of the descent.
      const comparator=require.resolve("assert/build/internal/util/comparisons.js");
      build.onLoad({filter:/comparisons[.]js$/},args=>{
        if (args.path!==comparator && fs.realpathSync(args.path)!==comparator) return;
        const source=fs.readFileSync(comparator,"utf8");
        // Keep these replacements exact so a dependency change fails at build
        // time instead of silently reverting a subset of the Node 24 behavior.
        let contents=source;
        function replace(before,after,count=1) {
          if(contents.split(before).length!==count+1) throw Error("Unexpected assert comparator: "+before);
          contents=contents.replaceAll(before,after);
        }
        replace("memos.position++;",
          "if (memos.val1.has(val1) || memos.val2.has(val2)) return false; memos.position++;");
        replace("return val1 == val2;",
          "return val1 == val2 || (numberIsNaN(val1) && numberIsNaN(val2));");
        replace("isBoxedPrimitive(val1) && !isEqualBoxedPrimitive(val1, val2)",
          "isBoxedPrimitive(val1) ? !isEqualBoxedPrimitive(val1, val2) : isBoxedPrimitive(val2)");
        replace("Date.prototype.getTime.call(val1) !== Date.prototype.getTime.call(val2)",
          "!objectIs(Date.prototype.getTime.call(val1), Date.prototype.getTime.call(val2))");
        replace("!areSimilarRegExps(val1, val2)", "val1.lastIndex !== val2.lastIndex || !areSimilarRegExps(val1, val2)");
        for (const name of ["val1","val2"]) {
          replace("getOwnNonIndexProperties("+name+", ONLY_ENUMERABLE)",
            "(strict ? getOwnNonIndexProperties("+name+", ONLY_ENUMERABLE) : Object.keys("+name+").filter(isNonIndex))",2);
        }
        return {contents,loader:"js"};
      });
      if (web) {
        build.onResolve({filter: /^\.\/bridge\.cjs$/}, args => {
          if (path.basename(args.importer) === "crypto.cjs") {
            return {path: path.join(here, "web-crypto-bridge.cjs")};
          }
        });
      } else {
        build.onResolve({filter: /^(http|https|zlib)$/}, args => {
          if (!args.importer.endsWith("/node-fetch/lib/index.js")) return;
          if (args.path === "zlib") return {path: path.join(here, "zlib-native.cjs")};
          return {path: args.path, namespace: "fetch-transport"};
        });
        build.onLoad({filter: /^https?$/, namespace: "fetch-transport"}, args => ({
          contents: 'module.exports = require("./fetch-timing.ts").transport(require("./' + args.path + '.cjs"));',
          loader: "js", resolveDir: here,
        }));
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
        if (Object.hasOwn(pure, id)) return {path: fs.realpathSync(path.join(here, "node_modules", pure[id]))};
      });
    },
  };
}
const nativeOnly = new Set(["fs", "fs/promises", "https",
  "dns", "dns/promises", "dgram", "node:sqlite", "child_process", "cluster", "wasi"]);
const names = new Set(registry.registered);
const webNames = new Set(registry.registered.filter(id => !nativeOnly.has(id)));
// Share a single table per application realm. Prefix-only modules such as
// node:sqlite must never shadow an npm package of the same bare name.
function resolver(available, mainFile = "", recordInput) { return {
  name: "one-node-module-instance",
  setup(build) {
    build.onResolve({filter: /^(node:|[a-z_])/}, args => {
      const id = args.path;
      const key = names.has(id) ? id : id.replace(/^node:/, "");
      if (available.has(key) && !id.startsWith("node:node:")) {
        // Only a registered CommonJS entry receives the runtime require binding.
        // Let its loader dispatch hooks and traces on every call, including hits.
        if (mainFile && args.importer === mainFile && args.kind === "require-call") {
          return {path: id, external: true};
        }
        const esm=args.kind==='import-statement'||args.kind==='dynamic-import';
        return {path: key, namespace: "core", suffix: esm ? '?esm' : ''};
      }
      if (id.startsWith("node:") || names.has(key)) return {errors: [{text: "Unsupported builtin " + id}]};
    });
    build.onLoad({filter: /.*/, namespace: "core"}, args => {
      const contents = args.suffix === "?esm" ? esmWrapper(args.path, available===webNames)
        : "module.exports = globalThis.__cavettoNodeModules[" + JSON.stringify(args.path) + "];";
      recordInput?.(args.namespace + ":" + args.path + args.suffix, contents);
      return {contents, loader: "js"};
    });
  },
}; }
const applicationPlugin = (web, recordInput) => resolver(web ? webNames : names, "", recordInput);
const app = resolver(names);
const webApp = resolver(webNames);

async function buildBootstrap(web = false) {
  fs.mkdirSync(path.join(here, "dist"), {recursive: true});
  await esbuild.build({...base, entryPoints: ["bootstrap.cjs"], outfile: web ? "dist/bootstrap-web.js" : "dist/bootstrap.js",
    // Keep the driver inside a lexical wrapper. The Worker roots the script's
    // completion value directly, without publishing a callable global.
    ...(web ? {globalName: "cavettoTimerDriver", banner: {js: "(() => {"},
      footer: {js: "return cavettoTimerDriver; })();"}} : {}),
    define: {__CAVETTO_WEB__: String(web), __CAVETTO_CHILD__: "false", __CAVETTO_BUILTINS__: JSON.stringify([...(web ? webNames : names)]),
      __CAVETTO_WEB_EXPORTS__: JSON.stringify(web ? webExports : {})},
    plugins: [codecBudgets, makeBoot(web)], minify: true, legalComments:"eof"});
}
// The loader transform must run inside each factory build as well as the
// enclosing application. Otherwise esbuild resolves import() before the hooks.
/** @param {{plugins?: import("esbuild").Plugin[]}} options */
async function entryFactory(absolute, ext, options = {}) {
  const plugins = options.plugins ?? [];
  const plugin = ext === ".cjs" ? resolver(names, absolute) : app;
  const result = await esbuild.build({...base, entryPoints: [absolute], plugins: [plugin, ...plugins],
    format: "cjs", write: false, bundle: true, sourcemap: false, logLevel: "silent"});
  return result.outputFiles[0].text.replace(/^#![^\n\r]*(\r?\n|$)/, "");
}
/** @param {(absolute: string) => import("esbuild").Plugin} [factoryPlugin] */
async function mainBanner(entries, factoryPlugin) {
  if (!Array.isArray(entries)) throw new TypeError("Expected main entry list");
  const cwd = process.cwd();
  const realCwd = fs.realpathSync(cwd);
  const seen = new Set();
  const checked = [];
  for (const entry of entries) {
    if (typeof entry !== "string") throw new TypeError("Expected main entry path string");
    const rest = entry.startsWith("./") ? entry.slice(2) : "";
    if (!rest || rest.includes("\\") || path.posix.isAbsolute(rest) || path.posix.normalize(rest) !== rest ||
      rest.split("/").some(part => !part || part === "." || part === "..")) {
      throw new Error("Expected a normalized ./relative main entry: " + entry);
    }
    if (seen.has(entry)) throw new Error("Duplicate main entry: " + entry);
    seen.add(entry);
    const ext = path.posix.extname(entry);
    if (ext !== ".cjs" && ext !== ".mjs") throw new Error("Main entry must be .cjs or .mjs: " + entry);
    const absolute = path.resolve(cwd, entry);
    let real;
    try { real = fs.realpathSync(absolute); } catch { throw new Error("Main entry not found: " + entry); }
    if (!real.startsWith(realCwd + path.sep)) throw new Error("Main entry escapes cwd: " + entry);
    if (!fs.statSync(real).isFile()) throw new Error("Main entry must be a file: " + entry);
    checked.push([entry, absolute, ext]);
  }
  const rows = [];
  for (const [entry, absolute, ext] of checked) {
    const code = await entryFactory(absolute, ext, {plugins: factoryPlugin ? [factoryPlugin(absolute)] : []});
    rows.push("[" + JSON.stringify(entry) + "," + JSON.stringify(ext === ".mjs" ? "module" : "commonjs") +
      ",function(exports,require,module,__filename,__dirname){" + code + "\n}]");
  }
  if (!rows.length) return "";
  return "globalThis.__cavettoInstallMainEntries([" + rows.join(",") + "]);";
}
// Worker inputs are compiled separately and covered by the parent bundle digest.
// They run in isolated SpiderMonkey realms without ambient host callbacks.
/** @param {string} entry
 * @param {{plugins?: import('esbuild').Plugin[], define?: Record<string,string>, after?: string, internalLoader?: boolean}} options
 */
async function workerSource(entry, {plugins = [], define = {}, after = "", internalLoader = false} = {}) {
  // Bare and node:-prefixed requires, ESM imports and getBuiltinModule
  // must all observe the same per-realm exports. The loader stays separate.
  /** @param {"http"|"http2"|"tls"} id @param {string} source */
  function localAlias(id,source) {
    return 'require("./local-builtin.cjs")('+JSON.stringify(id)+','+JSON.stringify(webExports[id])+','+source+')';
  }
  /** @type {Record<string,string>} */
  const aliases = internalLoader ? {} : {
    assert: 'require("./assert-install.cjs")',
    "assert/strict": 'require("./assert-install.cjs").strict',
    "path/posix": 'require("./path-install.cjs").posix',
    "path/win32": 'require("./path-install.cjs").win32',
    "util/types": 'require("util").types',
    sys: 'require("util")',
    string_decoder: 'require("./string-decoder.ts")',
    diagnostics_channel: 'require("./diagnostics.ts")',
    perf_hooks: 'require("./performance-install.cjs")',
    querystring: 'require("./querystring.cjs")',
    url: 'require("./url-install.cjs")',
    http: localAlias("http",'require("./http-headers.ts")'),
    http2: localAlias("http2",'require("./http2-settings.ts")'),
    tls: localAlias("tls",'{...require("./tls-identity.ts"), ...require("./alpn.ts")}'),
    readline: 'require("./readline.ts")',
    "readline/promises": 'require("./readline.ts").promises',
    "stream/web": 'require("./web-stream-install.cjs").web',
    "stream/consumers": 'require("./stream-consumers.ts")',
  };
  const lookup = internalLoader ? [] : [
    ...Object.keys(aliases), "path", "net",
  ];
  const workerPort = {name: "worker-port", setup(build) {
    build.onResolve({filter: /^(?:node:)?[a-z0-9_-]+(?:\/[a-z0-9_-]+)?$/}, args => {
      const id=args.path.replace(/^node:/,"");
      if (!Object.hasOwn(aliases,id)) return;
      // Installation patches the original npm module, not its public proxy.
      if (id==="assert" && path.dirname(args.importer)===here &&
          /^assert(?:ions|-[a-z]+)\.ts$/.test(path.basename(args.importer))) return;
      return {path:id, namespace:"worker-builtin"};
    });
    build.onLoad({filter:/.*/,namespace:"worker-builtin"}, args => ({
      // Cache the util alias before warning listeners can reenter sys.
      contents:"module.exports = "+aliases[args.path]+";"+
        (args.path === "sys" ? 'process.emitWarning("sys is deprecated. Use util instead.", "DeprecationWarning", "DEP0025");' : ""),
      loader:"js", resolveDir:here,
    }));
    build.onResolve({filter: /^node:sqlite$/}, () => ({path: path.join(here, "sqlite.ts")}));
    build.onResolve({filter: /^\.\/bridge\.cjs$/}, args => {
      if (args.importer === path.join(here, "sqlite.ts")) return {path: path.join(here, "worker-sqlite-provider.ts")};
    });
    build.onResolve({filter: /^(node:)?crypto$/}, () => ({path: path.join(here, "crypto.cjs")}));
    build.onResolve({filter: /^(node:)?child_process$/}, () => ({path: path.join(here, "command-sync.ts")}));
    // The Worker constructor is shared, but only the root application can
    // own file/socket leases or call its general-purpose control provider.
    build.onResolve({filter: /^\.\/worker-provider\.ts$/}, args => {
      if (args.importer === path.join(here, "worker-instance.ts")) {
        return {path: path.join(here, "worker-child-provider.ts")};
      }
    });
    build.onResolve({filter: /^\.\/command-provider\.ts$/}, () => ({path: path.join(here, "worker-command-provider.ts")}));
    build.onResolve({filter: /^(node:)?fs$/}, () => ({path: path.join(here, "worker-fs.ts")}));
    build.onResolve({filter: /^(node:)?net$/}, () => ({path: path.join(here, "worker-net.ts")}));
    build.onResolve({filter: /^(node:)?timers(\/promises)?$/}, args => {
      if (internalLoader) return {errors: [{text: "Unsupported loader builtin " + args.path}]};
      return {path: path.join(here, args.path.endsWith("/promises") ? "timer-promises.cjs" : "timers.cjs")};
    });
    build.onResolve({filter: /^(node:)?worker_threads$/}, () => ({path: path.join(here, "child-port.ts")}));
  }};
  const start = `
    globalThis.process=require('./pure-process.cjs');
    if (__CAVETTO_INTERNAL_LOADER__) {
      globalThis.Buffer=require('buffer').Buffer;
    } else {
      require("./buffer-install.cjs");
      // SocketAddress.parse uses the same in-realm parser as the application.
      const {URL,URLSearchParams}=require("whatwg-url");
      Object.assign(globalThis,{URL,URLSearchParams});
      require("./thread-timers.ts").install();
      const {on,once}=require("./event-iterator.ts");
      const {addAbortListener}=require("./event-abort-listener.ts");
      Object.assign(require("events"),{on,once,addAbortListener},require("./event-listeners.ts"));
    }
    globalThis.crypto=require('crypto').webcrypto;
    const util=Object.assign(require("util"),require("./handled-promise.ts"),{getCallSites:require("./call-sites.ts").getCallSites});
    if (!__CAVETTO_INTERNAL_LOADER__) {
      require("./timer-wait.cjs");
      require("perf_hooks");
      require("./path-install.cjs");
      require("./web-stream-install.cjs");
      globalThis.URLPattern=require("url").URLPattern;
      // Project the local allowlists before user code can modify builtins.
      require("http");
      require("http2");
      require("tls");
      require("./stream-install.cjs");
      require("./util-install.cjs");
      require("./assert-install.cjs");
    }
    function setTraceSigInt(enable) {
      throw Object.assign(new TypeError("Calling util.setTraceSigInt is not supported in workers"),
        {code:"ERR_WORKER_UNSUPPORTED_OPERATION"});
    }
    Object.defineProperty(setTraceSigInt,"name",{value:"setTraceSigInt",configurable:true});
    util.setTraceSigInt=setTraceSigInt;
    process.execve=function execve(execPath) {
      throw Object.assign(new TypeError("Calling process.execve is not supported in workers"),
        {code:"ERR_WORKER_UNSUPPORTED_OPERATION"});
    };
    require('worker_threads');
    if (!__CAVETTO_INTERNAL_LOADER__) {
      process.emitWarning=require("./process-warning.ts").warningEmitter(process,(...args)=>process.nextTick(...args));
    }
    require('./worker-sqlite-provider.ts');
    process.getBuiltinModule=id=>{
      if(typeof id!=="string")throw Object.assign(new TypeError('Expected a string module id'),{code:"ERR_INVALID_ARG_TYPE"});
      if(id==="node:sqlite")return require('node:sqlite');
      const name=id.replace(/^node:/,"");
      if(!__CAVETTO_INTERNAL_LOADER__){
        if(name==="timers")return require("./timers.cjs");
        if(name==="timers/promises")return require("./timer-promises.cjs");
        if(name==="stream")return require("stream");
        if(name==="stream/promises")return require("./stream-promises.cjs");
      }
      switch(name){
        ${lookup.map(id => `case ${JSON.stringify(id)}:return require(${JSON.stringify(id)});`).join("\n")}
        case "fs":return require("fs");
        case "worker_threads":return require("worker_threads");
        case "util":${internalLoader ? 'case "sys":' : ''}return util;
        case "process":return process;
        case "crypto":return require("crypto");
        case "buffer":return require("buffer");
        case "events":return require("events");
      }
    };
    require(${JSON.stringify(path.resolve(entry))});
    ${after}
  `;
  const result = await esbuild.build({...base, stdin:{contents:start,resolveDir:here},
    define:{...define,__CAVETTO_WEB__:"false",__CAVETTO_CHILD__:"true",__CAVETTO_INTERNAL_LOADER__:String(internalLoader)},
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
module.exports = {base, app, webApp, applicationPlugin, buildBootstrap, entryFactory, mainBanner, workerSource,literalWorkerEntries};
if (require.main === module) (async () => {
  await buildBootstrap(process.argv.includes("--web"));
  if (process.argv.includes("--bootstrap-only")) return;
  const fixture=path.join(here,"worker-file-revoke.cjs");
  const define={__filename:JSON.stringify("/worker-file-revoke.cjs")};
  const workers={"/worker-file-revoke.cjs":await workerSource(fixture,{define})};
  const banner={js:"// cavetto-workers "+JSON.stringify(workers).replaceAll("\u2028","\\u2028").replaceAll("\u2029","\\u2029")};
  await esbuild.build({...base,entryPoints:[fixture],outfile:"dist/worker-file-revoke.js",define,banner,plugins:[app]});
  await esbuild.build({...base, entryPoints: ['driver.cjs','pool.cjs','p0-smoke.cjs','fs-handles-smoke.cjs','api-inventory.cjs','r5-express.cjs','r5-koa.cjs','r5-fastify.cjs','r5-ws.cjs','r6-crypto.cjs','r6-context.cjs','r6-api-inventory.cjs','r7-asym.cjs','r81-cipher.cjs','r82-rsa.cjs','r83-ecdh.cjs','r84-scrypt-hkdf.cjs','r85-encrypted-keys.cjs', "portable-smoke.ts"],
    outdir: "dist", plugins: [app], minify: false});
  await buildBootstrap(true);
  await esbuild.build({...base, entryPoints: ["web.cjs"], outfile: "dist/web.js",
    plugins: [webApp], minify: true});
  console.log("bundled", fs.statSync(path.join(here, "dist/bootstrap.js")).size,
    fs.statSync(path.join(here, "dist/driver.js")).size);
})().catch(error => {console.error(error); process.exitCode = 1;});
