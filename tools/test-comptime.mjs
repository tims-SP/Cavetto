import assert from "node:assert/strict";
import { readFileSync, mkdtempSync, mkdirSync, writeFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import vm from "node:vm";
import { createComptime } from "./comptime.mjs";

const build = (target, profile) => spawnSync(process.execPath, ["tools/build.mjs", "--target=" + target, "--profile=" + profile], {
  encoding: "utf8", timeout: 30000,
});
let passed = 0;
const test = async (name, fn) => { await fn(); passed++; console.log("PASS", name); };

for (const profile of ["release", "debug"]) {
  await test("real Cavetto " + profile + " Solid 2 build, executes Scene mutations and constant data", () => {
    const before = Date.now();
    const b = build("comptime-smoke", profile);
    assert.equal(b.status, 0, b.stderr || b.stdout);
    const after = Date.now();
    const file = "dist/comptime-smoke" + (profile === "debug" ? ".debug" : "") + ".js";
    const content = readFileSync(file, "utf8");
    const sandbox = { console, queueMicrotask, setTimeout, clearTimeout, performance };
    // Different runtime clocks prove that the two build timestamps are embedded.
    vm.runInNewContext("Date.now = () => 1; Math.random = () => -1;", sandbox);
    vm.runInNewContext(content, sandbox, { timeout: 5000 });
    const { results, crossBuild, scene, mutations, shadow } = JSON.parse(JSON.stringify(sandbox.__comptimeTest));
    assert.deepEqual({
      sin: results.sin, pow: results.pow, nested: results.nested, scalar: results.scalar,
      asserted: results.asserted, defaultImport: results.defaultImport,
      importedInCallback: results.importedInCallback, asyncData: results.asyncData,
      asyncInline: results.asyncInline, loop: results.loop, typed: results.typed,
      macroArgExpression: results.macroArgExpression, shadow,
    }, {
      sin: Math.sin(1), pow: 8, nested: 16, scalar: 100, asserted: 9, defaultImport: 12,
      importedInCallback: [1, 4, 9], asyncData: { values: [9, 18], label: "macro-data" },
      asyncInline: { flag: true, data: [1, 2] }, loop: 45, typed: 8, macroArgExpression: 64, shadow: 4,
    });
    assert.deepEqual(results.chains, {
      macroScalar: 81, inlineScalar: 100,
      inlineArrayToMacro: 9, macroArrayToMacro: 12,
      inlineArrayToInline: 9, macroArrayToInline: 12,
      macroObjectToMacro: 21, macroObjectToInline: 3,
      inlineObjectToMacro: 17, inlineObjectToInline: 7,
      asyncMacroToMacro: 15, asyncInlineToMacro: 5,
      nestedCalls: 15, scalarRead: 3,
    });
    assert.deepEqual(results.cross, {
      direct: crossBuild, indirect: crossBuild, array: 12, object: 27, scalar: 49,
      chained: 144, inline: [7,9,11], indirectData: 12, indirectObject: 3,
      runtimeScalar: 7, runtimeProperty: 3,
    });
    assert(crossBuild.time >= before && crossBuild.time <= after);
    assert(crossBuild.random >= 0 && crossBuild.random < 1);
    for (const time of [results.timeFromModule, results.timeFromInline]) assert(time >= before && time <= after);
    for (const n of [results.randomFromModule, results.randomFromInline]) assert(n >= 0 && n < 1);
    const labels = scene.children[0].children.map(n => [n.attrs.id, n.children[0].text]);
    assert.deepEqual(labels, [["macro-label", "49"], ["inline-label", "27"], ["array-chain", "6"], ["object-chain", "4"], ["cross-array", "12"], ["cross-object", "3"], ["ts-label", "100"]]);
    for (const value of ["49", "27", "6", "4", "12", "3", "100"]) assert(mutations.some(op => op[0] === "create" && op[2] === "text" && op[4] === value));
    const manifest = JSON.parse(readFileSync(file + ".manifest.json", "utf8"));
    const buildOnly = manifest.modules.filter(m => m.module_id.includes(".macro.") || m.module_id.includes("positive/helper.ts") || m.module_id.includes("define-macro.ts") || m.module_id.includes("constant-data.mjs"));
    assert(buildOnly.length >= 4);
    for (const m of buildOnly) assert.equal(m.hmr_accepted, false);
    // The input graph records build-only files, but the runtime must not import them.
    assert.doesNotMatch(content.split("//# sourceMappingURL=")[0], /import\s+[^;]*\.macro\.|\bdefineConstant\(/);
    if (profile === "debug") {
      const map = JSON.parse(readFileSync(file + ".map", "utf8"));
      assert(map.sources.some(s => s.endsWith("positive/main.tsx")));
      assert(map.sources.some(s => s.endsWith("positive/values.ts")));
    }
    console.log("  Scene texts:", labels.map(([id, value]) => id + "=" + value).join(", "), "| mutations:", mutations.length);
  });
  for (const [target, pattern] of [
    ["comptime-bad-forged", /CompileTime type assertion cannot create a constant/],
    ["comptime-bad-mutated", /runtime mutation or escape/],
    ["comptime-bad-cross-forged", /not a function or explicit defineConstant/],
    ["comptime-bad-cross-mutated", /runtime mutation or escape/],
    ["comptime-bad-direct-helper", /Build-only macro module reached runtime bundle/],
  ]) {
    await test("real Cavetto " + profile + " rejects " + target, () => {
      const r = build(target, profile);
      assert.notEqual(r.status, 0);
      assert.match(r.stderr, pattern);
    });
  }
  for (const [target, symbol] of [["comptime-bad-ts", "n"], ["comptime-bad-tsx", "props"]]) {
    await test("real Cavetto " + profile + " rejects " + target, () => {
      const r = build(target, profile);
      assert.notEqual(r.status, 0);
      assert.match(r.stderr, new RegExp("\\[comptime\\].*'" + symbol + "' is a runtime variable"));
    });
  }
}

const file = path.resolve("tests/comptime/positive/virtual.ts");
const compile = createComptime({ trusted: true });
const macro = 'import {square, payload, explode, sum, makeArray, makeObject, objectTotal} from "./math.macro.ts"; ';
for (const [name, source, pattern] of [
  ["parameter", "function f(x:number){return comptime(()=>x)}", /'x' is a runtime variable/],
  ["mutable binding", "let x=10; comptime(()=>x)", /'x' is a runtime variable/],
  ["runtime const", "const x=Date.now(); comptime(()=>x)", /'x' is a runtime variable/],
  ["runtime const alias", "const x=Date.now(); const y=x+1; comptime(()=>y)", /'y' is a runtime variable/],
  ["runtime object", "const o={x:1}; comptime(()=>o.x)", /'o' is a runtime variable/],
  ["mutable parameter to macro", macro+"let n=2; square(n)", /'n' is a runtime variable/],
  ["runtime argument expression", macro+"function f(n:number){return square(n*2)}", /'n' is a runtime variable/],
  ["runtime const to macro", macro+"const x=Math.random(); square(x)", /'x' is a runtime variable/],
  ["application function", "function getWidth(){return 2}; comptime(()=>getWidth())", /'getWidth' is a runtime variable/],
  ["application import", 'import {twice} from "./helper.ts"; comptime(()=>twice(5))', /'twice' is a runtime variable/],
  ["application this", macro+"function f(){return square(this)}", /Cannot capture application this/],
  ["write external variable", "let x=1; comptime(()=>{x=2;return 3})", /Cannot write application variable/],
  ["write external macro argument", macro+"let x=1; square(x=2)", /Cannot write application variable/],
  ["write from loop", "let x=1; comptime(()=>{for(x of [1]){} return 1})", /Cannot write application variable/],
  ["macro reference escape", macro+"const f=square;", /must be called directly/],
  ["comptime reference escape", "const f=comptime;", /not a runtime value/],
  ["wrong marker shape", "comptime(1)", /zero-argument function/],
  ["async direct without await", macro+"const x=payload(2)", /async macro requires await/],
  ["macro exception", macro+"explode()", /macro exception/],
  ["non-literal result", "comptime(()=>new Date())", /plain object/],
  ["function result", "comptime(()=>()=>2)", /literal data value/],
  ["cyclic result", "comptime(()=>{const a:any={};a.self=a;return a})", /cycles/],
  ["unknown global", "comptime(()=>runtimeGlobal)", /runtime variable/],
  ["forged primitive", macro+"const x=Date.now() as CompileTime<number>; square(x)", /type assertion cannot create a constant/],
  ["forged object", macro+"const x=[1,2] as unknown as CompileTime<number[]>; sum(x)", /type assertion cannot create a constant/],
  ["forged inline argument", macro+"square(Date.now() as CompileTime<number>)", /type assertion cannot create a constant/],
  ["forged inline callback", "comptime(()=>Date.now() as CompileTime<number>)", /type assertion cannot create a constant/],
  ["forged annotation", macro+"const x:CompileTime<number>=Date.now() as any; square(x)", /type annotation cannot create a constant/],
  ["forged type alias", macro+"type C=CompileTime<number>; const x=Date.now() as C; square(x)", /runtime variable/],
  ["forged object type alias", macro+"type C=CompileTime<number[]>; const x=[1,2] as unknown as C; sum(x)", /runtime variable/],
  ["forged parameter", macro+"function f(x:CompileTime<number>){return square(x)}", /runtime variable/],
  ["mutable compile result", macro+"let x=makeArray(1); sum(x)", /runtime variable/],
  ["ordinary readonly array", macro+"const x=[1,2] as const; sum(x)", /runtime variable/],
  ["object member assignment", macro+"const x=makeObject([1]); x.nested.count=9; objectTotal(x)", /runtime mutation or escape/],
  ["array alias mutation", macro+"const x=makeArray(1); const y=x; y.push(2); sum(x)", /runtime mutation or escape/],
  ["array optional mutation", macro+"const x=makeArray(1); x?.push(2); sum(x)", /runtime mutation or escape/],
  ["destructuring assignment", macro+"const x=makeArray(1); [x[0]]=[9]; sum(x)", /runtime mutation or escape/],
  ["array computed write", macro+"const x=makeArray(1); x[0]=9; sum(x)", /runtime mutation or escape/],
  ["nested object escape", macro+"const x=makeObject([1]); Object.assign(x.nested,{count:9}); objectTotal(x)", /runtime mutation or escape/],
  ["unknown runtime function", macro+"const x=makeArray(1); function f(a:any){} f(x); sum(x)", /runtime mutation or escape/],
  ["export escape", macro+"export const x=makeArray(1); sum(x)", /escapes through an export/],
  ["named export escape", macro+"const x=makeArray(1); export {x}; sum(x)", /runtime mutation or escape/],
  ["export alias escape", macro+"const x=makeArray(1); export const y=x; sum(x)", /escapes through an export/],
  ["frozen snapshot mutation", "const x=comptime(()=>[1,2]); comptime(()=>{x.push(3);return x.length})", /extensible|read.only|frozen/],
  ["unmarked module constant", macro+'import { RAW } from "./constants.macro.ts"; square(RAW)', /not a function or explicit defineConstant|called directly/],
  ["forged module constant", 'import { FORGED } from "./constants.macro.ts"; comptime(()=>FORGED)', /not a function or explicit defineConstant/],
  ["forged ordinary helper", macro+'import {defineConstant} from "../../../tools/define-macro.ts"; const fake=defineConstant(Date.now()); square(fake)', /runtime variable/],
  ["imported array mutation", macro+'import { DATA } from "./constants.macro.ts"; DATA.push(9); sum(DATA)', /runtime mutation or escape/],
  ["imported alias mutation", macro+'import { DATA } from "./constants.macro.ts"; const alias=DATA; alias[0]=9; sum(DATA)', /runtime mutation or escape/],
  ["imported object mutation", 'import { CONFIG } from "./constants.macro.ts"; CONFIG.nested.count=8; comptime(()=>CONFIG)', /runtime mutation or escape/],
  ["imported object escape without macro", 'import { CONFIG } from "./constants.macro.ts"; console.log(CONFIG)', /runtime mutation or escape/],
  ["imported constant reassignment", 'import { SIZE } from "./constants.macro.ts"; SIZE=9; comptime(()=>SIZE)', /Cannot reassign/],
  ["imported frozen array build mutation", 'import { DATA } from "./constants.macro.ts"; comptime(()=>{DATA.push(9);return DATA.length})', /extensible|read.only|frozen/],
  ["shared macro frozen array mutation", 'import { mutateData } from "./constants.macro.ts"; mutateData()', /extensible|read.only|frozen/],
  ["shared macro frozen nested object mutation", 'import { mutateConfig } from "./constants.macro.ts"; mutateConfig()', /read.only|frozen/],
  ["nested marker unsupported", "comptime(()=>comptime(()=>1))", /Nested comptime/],
]) {
  await test("reject " + name, () => assert.rejects(compile(source, file), pattern));
}
await test("structured chaining through const aliases and nested properties", async () => {
  const r = await compile(macro + 'const arr=makeArray(1); const alias=arr; const obj=makeObject(alias); const next=comptime(()=>({list:obj.numbers.map(n=>n+1)})); export const value=sum(next.list);', file);
  assert.match(r.code, /value = 15/);
  assert.doesNotMatch(r.code, /\.macro\.ts|comptime\(/);
});
await test("ordinary local comptime function is not transformed", async () => {
  assert.equal(await compile("function comptime(x:number){return x} comptime(3)", file), null);
});
await test("literal types, inline macro args, and no residual call", async () => {
  const r = await compile(macro + 'const base=3; export const x=square(Math.pow(base,2)); export const y=comptime(()=>({a:[1,2],b:undefined,c:-0}));', file);
  assert.match(r.code, /x = 81/);
  assert.match(r.code, /void 0/);
  assert.match(r.code, /-0/);
  assert.doesNotMatch(r.code, /\.macro\.ts|comptime\(/);
  assert(r.watchFiles.some(f => f.endsWith("helper.ts")));
});
await test("shared dependency executes exactly once per build, including concurrent consumers; fresh build observes dependency edits", async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "cavetto-constant-"));
  try {
    const file = name => path.join(dir, name);
    const helper = "./" + path.relative(dir, path.resolve("tools/define-macro.ts")).split(path.sep).join("/");
    const counter = file("counter.txt");
    writeFileSync(file("seed.ts"), "export const seed=10;");
    writeFileSync(file("data.macro.ts"), `import {defineConstant} from ${JSON.stringify(helper)};
      import {seed} from "./seed.ts"; import {appendFileSync} from "node:fs";
      appendFileSync(${JSON.stringify(counter)}, "x");
      export const DATA=defineConstant({seed, nonce:Math.random()});`);
    for (const name of ["left", "right"]) writeFileSync(file(name+".macro.ts"),
      'import {DATA} from "./data.macro.ts"; export const read=()=>DATA;');
    const run = async expected => {
      const compile = createComptime({ trusted: true });
      const inputs = [
        ['import {DATA} from "./data.macro.ts"; export const result=comptime(()=>DATA);', "direct.ts"],
        ['import {read} from "./left.macro.ts"; export const result=read();', "left.tsx"],
        ['import {read} from "./right.macro.ts"; export const result=read();', "right.ts"],
      ];
      const results = await Promise.all(inputs.map(([source, name]) => compile(source, file(name))));
      for (const r of results) {
        assert(r.watchFiles.includes(file("data.macro.ts")));
        assert(r.watchFiles.includes(file("seed.ts")));
      }
      const values = results.map(r=>JSON.parse(JSON.stringify(vm.runInNewContext(r.code.replace("export const result =", "result =")+"; result", {}))));
      assert.equal(values[0].seed, expected);
      assert.deepEqual(values, [values[0], values[0], values[0]]);
      return values[0];
    };
    const first = await run(10);
    assert.equal(readFileSync(counter,"utf8"),"x");
    writeFileSync(file("seed.ts"), "export const seed=20;");
    const second = await run(20);
    assert.equal(readFileSync(counter,"utf8"),"xx");
    assert.notEqual(first.nonce,second.nonce);
  } finally { rmSync(dir,{recursive:true,force:true}); }
});
await test("explicit marker identity and literal-only data are enforced in macro modules", async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "cavetto-invalid-constant-"));
  try {
    const file = name => path.join(dir, name);
    const helper = "./" + path.relative(dir, path.resolve("tools/define-macro.ts")).split(path.sep).join("/");
    const prefix = `import {defineConstant} from ${JSON.stringify(helper)}; `;
    const cases = [
      ["fake", 'const defineConstant=(x:any)=>x; export const X=defineConstant(42);', /not a function or explicit defineConstant/],
      ["let", prefix+'export let X=defineConstant(42);', /not a function or explicit defineConstant/],
      ["date", prefix+'export const X=defineConstant(new Date());', /plain object/],
      ["accessor", prefix+'export const X=defineConstant({get data(){throw Error("getter executed")}});', /enumerable string data properties/],
      ["cycle", prefix+'const a:any={};a.self=a;export const X=defineConstant(a);', /cycles/],
      ["function", prefix+'export const X=defineConstant(()=>42);', /literal data value/],
    ];
    for (const [name, source, pattern] of cases) {
      writeFileSync(file(name+".macro.ts"),source);
      await assert.rejects(createComptime({ trusted: true })(`import {X} from "./${name}.macro.ts"; comptime(()=>X)`,file("main.ts")),pattern);
    }
  } finally { rmSync(dir,{recursive:true,force:true}); }
});
await test("circular macro module imports fail rather than deadlocking", async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "cavetto-cycle-"));
  try {
    writeFileSync(path.join(dir,"a.macro.ts"), 'import {b} from "./b.macro.ts"; export const a=()=>b();');
    writeFileSync(path.join(dir,"b.macro.ts"), 'import {a} from "./a.macro.ts"; export const b=()=>a();');
    await assert.rejects(createComptime({ trusted: true })('import {a} from "./a.macro.ts"; a()',path.join(dir,"main.ts")), /Circular macro module dependency/);
  } finally { rmSync(dir,{recursive:true,force:true}); }
});
await test("existing --changed selector rebuilds every macro consumer and skips unrelated apps", async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "cavetto-comptime-hmr-"));
  const buildTool = path.resolve("tools/build.mjs");
  try {
    const put = (name, source) => {
      const file = path.join(dir, name);
      mkdirSync(path.dirname(file), { recursive: true });
      writeFileSync(file, source);
    };
    const apps = ["solid/main", "foundation/shell", "foundation/shell-deck",
      "foundation/feed-reader", "foundation/staging-board", "foundation/file-manager",
      "foundation/home", "foundation/images", "foundation/books", "foundation/video",
      "settings-solid/main", "settings-redux/main", "uikit-showcase/main"];
    for (const app of apps) put("apps/" + app + ".tsx", 'console.log("unchanged");');
    put("packages/cavetto-test-sdk/src/index.ts", "export const fixture = 1;");
    put("shared/seed.ts", "export const seed = 41;");
    put("shared/value.macro.ts", 'import { seed } from "./seed.ts"; export const get = () => seed;');
    for (const app of apps.slice(0, 2)) put("apps/" + app + ".tsx",
      'import { get } from "../../shared/value.macro.ts"; console.log(get());');
    const rebuild = (...args) => {
      const result = spawnSync(process.execPath, [buildTool, "--all", "--profile=debug", ...args], {
        cwd: dir, encoding: "utf8", timeout: 30000,
      });
      assert.equal(result.status, 0, result.stderr);
      return result.stderr;
    };
    const manifest = app => JSON.parse(readFileSync(path.join(dir, "dist/" + app + ".debug.js.manifest.json"), "utf8"));
    rebuild();
    const before = ["solid", "shell", "books"].map(manifest);
    put("shared/seed.ts", "export const seed = 42;");
    const log = rebuild("--changed=shared/seed.ts");
    assert.match(log, /dist[\\/]solid\.debug\.js/);
    assert.match(log, /dist[\\/]shell\.debug\.js/);
    assert.doesNotMatch(log, /dist[\\/]books\.debug\.js/);
    const after = ["solid", "shell", "books"].map(manifest);
    for (let i = 0; i < 2; i++) {
      assert.notEqual(before[i].artifact_digest, after[i].artifact_digest);
      const dep = after[i].modules.find(m => m.module_id === "shared/seed.ts");
      assert(dep && !dep.hmr_accepted);
      assert.notEqual(dep.digest, before[i].modules.find(m => m.module_id === dep.module_id).digest);
    }
    assert.deepEqual(before[2], after[2]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
console.log(`COMPTIME: ${passed} checks passed`);
