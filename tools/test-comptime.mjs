import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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
    const { results, scene, mutations, shadow } = JSON.parse(JSON.stringify(sandbox.__comptimeTest));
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
    for (const time of [results.timeFromModule, results.timeFromInline]) assert(time >= before && time <= after);
    for (const n of [results.randomFromModule, results.randomFromInline]) assert(n >= 0 && n < 1);
    const labels = scene.children[0].children.map(n => [n.attrs.id, n.children[0].text]);
    assert.deepEqual(labels, [["macro-label", "49"], ["inline-label", "27"], ["array-chain", "6"], ["object-chain", "4"], ["ts-label", "100"]]);
    for (const value of ["49", "27", "6", "4", "100"]) assert(mutations.some(op => op[0] === "create" && op[2] === "text" && op[4] === value));
    const manifest = JSON.parse(readFileSync(file + ".manifest.json", "utf8"));
    assert(!manifest.modules.some(m => m.module_id.includes(".macro.") || m.module_id.includes("positive/helper.ts") || m.module_id.includes("define-macro.ts")));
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
const compile = createComptime();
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
console.log(`COMPTIME: ${passed} checks passed`);
