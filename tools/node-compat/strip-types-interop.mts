// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {existsSync,mkdirSync,mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = resolve(process.argv[2] ?? "");
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_strip98 and Node.js 24.24.0");
const work = mkdtempSync(join(tmpdir(), "cavetto-strip-"));
const appStorage = join(work, "app");
mkdirSync(appStorage, {recursive: true});
const bootstrap = join(import.meta.dirname, "dist/bootstrap.js");
const prelude = `const m = process.getBuiltinModule("module");`;
const report = `const report = value => {
  const json = JSON.stringify({status:value.status,payload:JSON.stringify(value)});
  if (typeof cavettoEmit === "function") {
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",json],["insert",1,2,null]]));
  } else console.log("result=" + json);
};`;
const fail = `catch (error) { report({status: "FAIL", message: String(error), stack: error.stack}); }`;

const file = join(work, "strip.cjs");

type Packet = {status?: unknown, payload?: unknown} & Record<string, unknown>;
type Engine = "node" | "native";

function spawnRun(cmd: string, args: string[], env: Record<string, string>) {
  const clean: Record<string, string> = {...(process.env as Record<string, string>)};
  for (const key of ["PRE_FILE", "NODE_OPTIONS", "BENCH_DENY"]) delete clean[key];
  const r = spawnSync(cmd, args, {cwd: work, encoding: "utf8", timeout: 60000, env: {...clean, ...env}});
  assert.equal(r.status, 0, `${cmd} exited ${r.status}: ${r.error?.message ?? (r.stdout + r.stderr).slice(0, 2000)}`);
  return r;
}

function run(engine: Engine): {packet: Packet, raw: string} {
  const cmd = engine === "node" ? process.execPath : executable;
  const args = engine === "node" ? [file] : [bootstrap, file, appStorage];
  const r = spawnRun(cmd, args, {BENCH_DENY: "1"});
  const raw = r.stdout ?? "";
  const output = raw.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(output, `missing result line: ${raw.slice(0, 1500)}`);
  const packet = JSON.parse(JSON.parse(output).payload) as Packet;
  assert.equal(packet.status, "PASS", JSON.stringify(packet).slice(0, 1500));
  return {packet, raw};
}

const cases = `
const probe = [
  ["unset", undefined],
  ["strip", {mode: "strip"}],
  ["transform", {mode: "transform"}],
  ["sourceUrl", {sourceUrl: "file:///src/in.ts"}],
  ["baseUrl", {sourceUrl: "https://example.test/a/by.ts"}],
  ["empty", {}],
  ["stripMapTrue", {mode: "strip", sourceMap: true}],
  ["stripMapFalse", {mode: "strip", sourceMap: false}],
  ["transformMapTrue", {mode: "transform", sourceMap: true}],
  ["badMode", {mode: "bogus"}],
  ["badSourceMap", {mode: "transform", sourceMap: "x"}],
  ["badSourceUrl", {sourceUrl: 7}],
];
const call = fn => {
  try { return {ok: true, value: fn()}; }
  catch (error) { return {ok: false, name: error.name, code: error.code, message: error.message}; }
};
const results = {};
for (const [label, options] of probe) {
  const entry = {};
  for (const [name, source] of sources) {
    entry[name] = call(() => options === undefined
      ? m.stripTypeScriptTypes(source)
      : m.stripTypeScriptTypes(source, options));
  }
  results[label] = entry;
}
const transformCases = {};
for (const [name, source] of transformSources) {
  transformCases[name] = call(() => m.stripTypeScriptTypes(source, {mode: "transform"}));
  transformCases[name + ":map"] = call(() => m.stripTypeScriptTypes(source, {mode: "transform", sourceMap: true}));
  transformCases[name + ":map:url"] = call(() => m.stripTypeScriptTypes(source, {mode: "transform", sourceMap: true, sourceUrl: "https://cdn.test/in.ts"}));
}
const errors = {};
for (const [name, fn] of errorCases) errors[name] = call(fn);
const decodedMaps = {};
for (const [name, result] of Object.entries(transformCases)) {
  if (!result.ok || typeof result.value !== "string") continue;
  const marker = "//# sourceMappingURL=data:application/json;base64,";
  const at = result.value.lastIndexOf(marker);
  if (at < 0) { decodedMaps[name] = null; continue; }
  const text = result.value.slice(at + marker.length).trim();
  const code = result.value.slice(0, at);
  let decoded = null;
  try { decoded = JSON.parse(Buffer.from(text, "base64").toString("utf8")); }
  catch (error) { decoded = {decodeError: String(error)}; }
  decodedMaps[name] = {code, decoded};
}
report({status: "PASS", results, transformCases, errors, decodedMaps});
`;

const sourceCases: Array<[string, string]> = [
  ["annotation", "const x: number = 1;\nlet y : string = \"a\";\nvar z   :   boolean   = true;"],
  ["annotationExactWhitespace", "const  x   :   Array<number>  =  [1];\nlet y:  string  ;"],
  ["interface", "interface Foo { a: number; b?: string }\nconst value: number = 1;"],
  ["interfaceExported", "export interface Shape<T extends number> { size: T }\ntype Alias = Shape<1>;\nconst ok: Alias = {size: 1};"],
  ["generics", "function identity<T extends string>(value: T): T { return value; }\nfunction pair<A, B extends keyof A>(a: A, b: B): [A, B] { return [a, b]; }\nconst call = identity<string>(\"x\");"],
  ["optionalTypeArgs", "function g<T = string>(x?: T): T | undefined { return x; }"],
  ["arrow", "const add = (a: number, b: string): string => a + b;"],
  ["destructure", "const {a, b}: {a: number, b: string} = {a: 1, b: \"x\"};"],
  ["forLoop", "for (let i: number = 0; i < 2; i++) {\n  const j: number = i;\n}"],
  ["newlines", "const a: number = 1;\nconst b: string = \"2\";\n\nconst c = 3; // tail\n\n"],
  ["empty", ""],
  ["whitespaceOnly", "  \t  "],
  ["unicode", "const greeting: string = \"你好, 世界\";\nconst emoji: string = \"🚀 café\";\nconst café: number = 1;"],
  ["unicodeEscaped", "const s: string = \"\\\\u4f60\\\\u597d\";"],
  ["bom", "\\ufeffconst x: number = 1;"],
  ["shebang", "#!/usr/bin/env node\nconst flag: boolean = true;"],
  ["asExpression", "let x = 1 as number;\nlet y = (\"a\" as unknown) as string;\nlet z = 1 as const;"],
  ["nonNull", "const x = value!.field!.call();"],
  ["genericCall", "const list: Array<string> = [];\nconst map = new Map<string, number>();\nconst ok = list.length > 0;"],
  ["satisfies", "const obj = {a: 1} satisfies {a: number};"],
  ["declare", "declare const ambient: number;\ndeclare function fn(x: number): void;\nconst live: number = 1;"],
  ["importExportType", "import type {A} from \"./a.ts\";\nexport type B = {a: A};\nimport {run} from \"./run.ts\";\nexport {run};"],
  ["abstractClass", "abstract class Base { abstract run(x: number): string; }"],
  ["classField", "class C { private count: number = 0; public get(): number { return this.count; } }"],
  ["commentWithColons", "// x: number = 1\n/* y: string = \"no\" */\nconst real: number = 1;"],
  ["stringColons", "const s = \"a: number = 1\";\nconst t = 'b: string = \"x\"';\nconst u: number = 2;"],
  ["templateLiteral", "const name: string = \"world\";\nconst t = \`hello: \${name as string}!\`;\nconst u: number = 3;"],
  ["regexLiteral", "const r = /a: number/g;\nconst ok: boolean = r.test(\"a: number\");"],
  ["commentsAndStringsTogether", "const url = \"https://example.test/a:b\"; // : number\nconst re: RegExp = /x:y/;\nconst value: number = 1; /* trailing: string */"],
  ["keepSpaces", "const  a  =  1 ;\nlet b=2;"],
  ["genericsMultiline", "type Result<T> =\n  | {ok: true; value: T}\n  | {ok: false; error: string};\nconst r: Result<number> = {ok: true, value: 1};"],
  ["nestedGeneric", "const m: Map<string, Array<{id: number, tags: string[]}>> = new Map();"],
  ["typeOnlyBlock", "if (true) {\n  const ok: boolean = true;\n} else {\n  const no: boolean = false;\n}"],
  ["unicodeIdentifierType", "const 数据: Array<string> = [\"一\"];"],
  ["lineCommentTrailing", "const x = 1; // keep me: number"],
  ["genericFunctionType", "const fn: <T>(x: T) => T = x => x;"],
];
const transformSourceCases: Array<[string, string]> = [
  ["enum", "enum Color { Red, Green = 5, Blue }\nconst c: Color = Color.Green;"],
  ["enumString", "enum Dir { Up = \"UP\", Down = \"DOWN\" }\nconst d: Dir = Dir.Up;"],
  ["enumConstInitializer", "const seed = 3;\nenum N { A = 1, B = A + 1, C = seed }\nlet n: N = N.B;"],
  ["constEnum", "const enum Flag { On = 1, Off = 0 }\nlet f: Flag = Flag.On;"],
  ["enumExport", "export enum Status { Ok, Fail }\nconst s: Status = Status.Ok;"],
  ["namespace", "namespace NS { export const a: number = 1; }\nconst v = NS.a;"],
  ["namespaceNested", "namespace Outer { export namespace Inner { export const k: number = 2; } }\nconst v = Outer.Inner.k;"],
  ["parameterProperty", "class Point { constructor(public x: number, private y: string) {} }\nconst p = new Point(1, \"a\");"],
  ["annotationOnly", "const x: number = 1;\nlet y: string = \"a\";"],
  ["interfaceOnly", "interface I { a: number }\nconst y: I = {a: 1};"],
  ["arrow", "const add = (a: number, b: number): number => a + b;"],
  ["typeOnly", "type T = number;\nconst y: T = 1;"],
  ["enumAndFunction", "function wrap<T>(x: T): T { return x; }\nenum Kind { A, B }\nconst k: Kind = Kind.B;"],
  ["classImplements", "interface Named { name: string }\nclass Person implements Named { constructor(public name: string) {} }"],
  ["enumInInterface", "interface Wrapper { e: E }\nenum E { One = 1 }\nconst w: Wrapper = {e: E.One};"],
  ["unicode", "const name: string = \"你好\";\nenum 色 { 红, 蓝 }\nconst c: 色 = 色.红;"],
  ["noTypes", "const x = 1;\nconsole.log(x);"],
];

const writeBody = () => {
  const literal = (value: unknown) => JSON.stringify(value);
  const sourceArray = sourceCases.map(([name, text]) => `  [${literal(name)}, ${literal(text)}],`).join("\n");
  const transformArray = transformSourceCases.map(([name, text]) => `  [${literal(name)}, ${literal(text)}],`).join("\n");
  const errorLines: string[] = [];
  errorLines.push(`  ["stripEnum", () => m.stripTypeScriptTypes("enum E { A, B }", {mode: "strip"})],`);
  errorLines.push(`  ["stripConstEnum", () => m.stripTypeScriptTypes("const enum E { A = 1 }", {mode: "strip"})],`);
  errorLines.push(`  ["stripDefaultEnum", () => m.stripTypeScriptTypes("enum E { A }")],`);
  errorLines.push(`  ["stripNamespace", () => m.stripTypeScriptTypes("namespace N { export const a = 1; }")],`);
  errorLines.push(`  ["stripParameterProperty", () => m.stripTypeScriptTypes("class C { constructor(public x: number) {} }", {mode: "strip"})],`);
  errorLines.push(`  ["stripAngleAssertion", () => m.stripTypeScriptTypes("let x = <number>1;")],`);
  errorLines.push(`  ["syntaxMissingInit", () => m.stripTypeScriptTypes("const x = ;")],`);
  errorLines.push(`  ["syntaxUnclosedBrace", () => m.stripTypeScriptTypes("function f() {")],`);
  errorLines.push(`  ["syntaxUnexpectedToken", () => m.stripTypeScriptTypes("const x: number = = 1;")],`);
  errorLines.push(`  ["syntaxUnclosedString", () => m.stripTypeScriptTypes("const s = \\"abc;")],`);
  errorLines.push(`  ["syntaxBadType", () => m.stripTypeScriptTypes("const x: = 1;")],`);
  errorLines.push(`  ["syntaxTransformBroken", () => m.stripTypeScriptTypes("enum E { A", {mode: "transform"})],`);
  errorLines.push(`  ["invalidModeNumber", () => m.stripTypeScriptTypes("const x = 1;", {mode: 1})],`);
  errorLines.push(`  ["invalidModeString", () => m.stripTypeScriptTypes("const x = 1;", {mode: "stripmode"})],`);
  errorLines.push(`  ["invalidModeNull", () => m.stripTypeScriptTypes("const x = 1;", {mode: null})],`);
  errorLines.push(`  ["invalidSourceMapType", () => m.stripTypeScriptTypes("const x = 1;", {sourceMap: "yes"})],`);
  errorLines.push(`  ["invalidSourceMapNull", () => m.stripTypeScriptTypes("const x = 1;", {sourceMap: null})],`);
  errorLines.push(`  ["sourceMapStripMode", () => m.stripTypeScriptTypes("const x: number = 1;", {mode: "strip", sourceMap: true})],`);
  errorLines.push(`  ["sourceMapDefaultMode", () => m.stripTypeScriptTypes("const x: number = 1;", {sourceMap: true})],`);
  errorLines.push(`  ["sourceMapStripExplicitFalse", () => m.stripTypeScriptTypes("const x: number = 1;", {mode: "strip", sourceMap: false})],`);
  errorLines.push(`  ["invalidSourceUrlType", () => m.stripTypeScriptTypes("const x = 1;", {sourceUrl: 3})],`);
  errorLines.push(`  ["invalidSourceUrlNull", () => m.stripTypeScriptTypes("const x = 1;", {sourceUrl: null})],`);
  errorLines.push(`  ["invalidOptionsNull", () => m.stripTypeScriptTypes("const x = 1;", null)],`);
  errorLines.push(`  ["invalidOptionsString", () => m.stripTypeScriptTypes("const x = 1;", "strip")],`);
  errorLines.push(`  ["invalidOptionsNumber", () => m.stripTypeScriptTypes("const x = 1;", 1)],`);
  errorLines.push(`  ["invalidOptionsArray", () => m.stripTypeScriptTypes("const x = 1;", [])],`);
  errorLines.push(`  ["invalidSourceType", () => m.stripTypeScriptTypes(123)],
  ["invalidSourceMapFalseStrip", () => m.stripTypeScriptTypes("const x: number = 1;", {mode: "strip", sourceMap: false})],
  ["invalidSourceUrlEmpty", () => m.stripTypeScriptTypes("const x: number = 1;", {sourceUrl: ""})],
  ["sourceMapTransformFalse", () => m.stripTypeScriptTypes("const x: number = 1;", {mode: "transform", sourceMap: false})],`);
  return `${report}
${prelude}
try {
const sources = [
${sourceArray}
];
const transformSources = [
${transformArray}
];
const errorCases = [
${errorLines.join("\n")}
];
${cases}
} ${fail}`;
};

try {
  writeFileSync(file, writeBody());
  const r = run("node").packet;

  interface Outcome {ok: boolean, value?: string, code?: string, name?: string, message?: string}
  const results = r.results as Record<string, Record<string, Outcome>>;
  const strip = (results.strip ?? {}) as Record<string, Outcome>;
  const unset = (results.unset ?? {}) as Record<string, Outcome>;
  const get = (group: unknown, name: string): Outcome => {
    const record = (group ?? {}) as Record<string, unknown>;
    return (record[name] ?? {ok: false}) as Outcome;
  };
  assert.equal(get(strip, "annotation").ok, true);
  assert.equal(get(strip, "annotation").value, "const x         = 1;\nlet y          = \"a\";\nvar z                 = true;");
  assert.equal(get(strip, "annotationExactWhitespace").value, "const  x                      =  [1];\nlet y           ;");
  assert.equal(get(strip, "interface").value, "                                       \nconst value         = 1;");
  assert.equal(get(strip, "interfaceExported").value, "                                                    \n                      \nconst ok        = {size: 1};");
  assert.equal(get(strip, "generics").value, "function identity                  (value   )    { return value; }\nfunction pair                      (a   , b   )         { return [a, b]; }\nconst call = identity        (\"x\");");
  assert.equal(get(strip, "optionalTypeArgs").value, "function g            (x    )                { return x; }");
  assert.equal(get(strip, "arrow").value, "const add = (a        , b        )         => a + b;");
  assert.equal(get(strip, "destructure").value, "const {a, b}                         = {a: 1, b: \"x\"};");
  assert.equal(get(strip, "forLoop").value, "for (let i         = 0; i < 2; i++) {\n  const j         = i;\n}");
  assert.equal(get(strip, "newlines").value, "const a         = 1;\nconst b         = \"2\";\n\nconst c = 3; // tail\n\n");
  assert.equal(get(strip, "empty").value, "");
  assert.equal(get(strip, "whitespaceOnly").value, "  \t  ");
  assert.equal(get(strip, "unicode").value, "const greeting         = \"你好, 世界\";\nconst emoji         = \"🚀 café\";\nconst café         = 1;");
  assert.equal(get(strip, "unicodeEscaped").value, "const s         = \"\\\\u4f60\\\\u597d\";");
  assert.equal(get(strip, "bom").ok, false);
  assert.equal(get(strip, "bom").code, "ERR_INVALID_TYPESCRIPT_SYNTAX");
  assert.equal(get(strip, "shebang").value, "#!/usr/bin/env node\nconst flag          = true;");
  assert.equal(get(strip, "asExpression").value, "let x = 1          ;\nlet y = (\"a\"           )          ;\nlet z = 1         ;");
  assert.equal(get(strip, "nonNull").value, "const x = value .field .call();");
  assert.equal(get(strip, "genericCall").value, "const list                = [];\nconst map = new Map                ();\nconst ok = list.length > 0;");
  assert.equal(get(strip, "satisfies").value, "const obj = {a: 1}                      ;");
  assert.equal(get(strip, "declare").value, "                              \n                                     \nconst live         = 1;");
  assert.equal(get(strip, "importExportType").value, "                              \n                       \nimport {run} from \"./run.ts\";\nexport {run};");
  assert.equal(get(strip, "abstractClass").value, "         class Base {                                  }");
  assert.equal(get(strip, "classField").value, "class C {         count         = 0;        get()         { return this.count; } }");
  assert.equal(get(strip, "commentWithColons").value, "// x: number = 1\n/* y: string = \"no\" */\nconst real         = 1;");
  assert.equal(get(strip, "stringColons").value, "const s = \"a: number = 1\";\nconst t = 'b: string = \"x\"';\nconst u         = 2;");
  assert.equal(get(strip, "templateLiteral").value, "const name         = \"world\";\nconst t = `hello: ${name          }!`;\nconst u         = 3;");
  assert.equal(get(strip, "regexLiteral").value, "const r = /a: number/g;\nconst ok          = r.test(\"a: number\");");
  assert.equal(get(strip, "commentsAndStringsTogether").value, "const url = \"https://example.test/a:b\"; // : number\nconst re         = /x:y/;\nconst value         = 1; /* trailing: string */");
  assert.equal(get(strip, "keepSpaces").value, "const  a  =  1 ;\nlet b=2;");
  assert.equal(get(strip, "genericsMultiline").value, "                \n                        \n                               \nconst r                 = {ok: true, value: 1};");
  assert.equal(get(strip, "nestedGeneric").value, "const m                                                   = new Map();");
  assert.equal(get(strip, "typeOnlyBlock").value, "if (true) {\n  const ok          = true;\n} else {\n  const no          = false;\n}");
  assert.equal(get(strip, "unicodeIdentifierType").value, "const 数据                = [\"一\"];");
  assert.equal(get(strip, "lineCommentTrailing").value, "const x = 1; // keep me: number");
  assert.equal(get(strip, "genericFunctionType").value, "const fn                 = x => x;");
  assert.deepEqual(get(unset, "annotation"), get(strip, "annotation"));
  assert.equal(get(get(results, "empty"), "annotation").ok, true);
  assert.equal(get(get(results, "empty"), "annotation").value, get(strip, "annotation").value);
  assert.equal(get(get(results, "stripMapFalse"), "annotation").ok, true);

  const withUrl = (results.sourceUrl ?? {}) as Record<string, Outcome>;
  assert.equal(get(withUrl, "annotation").value, get(strip, "annotation").value + "\n\n//# sourceURL=file:///src/in.ts");
  assert.equal(get(withUrl, "empty").value, "\n\n//# sourceURL=file:///src/in.ts");
  assert.equal(get(withUrl, "whitespaceOnly").value, "  \t  \n\n//# sourceURL=file:///src/in.ts");
  assert.equal(get(withUrl, "newlines").value, get(strip, "newlines").value + "\n\n//# sourceURL=file:///src/in.ts");
  assert.equal(get(withUrl, "interface").value, get(strip, "interface").value + "\n\n//# sourceURL=file:///src/in.ts");
  assert.equal(get(withUrl, "commentWithColons").value, get(strip, "commentWithColons").value + "\n\n//# sourceURL=file:///src/in.ts");
  const baseResult = get(get(results, "baseUrl"), "annotation");
  assert.equal(baseResult.value, get(strip, "annotation").value + "\n\n//# sourceURL=https://example.test/a/by.ts");
  assert.equal(get(get(results, "stripMapTrue"), "annotation").ok, false);
  assert.equal(get(get(results, "stripMapTrue"), "annotation").code, "ERR_INVALID_ARG_VALUE");
  assert.deepEqual(get(get(results, "stripMapFalse"), "annotation"), get(strip, "annotation"));
  assert.equal(get(get(results, "transformMapTrue"), "annotation").ok, true);
  assert.ok(get(get(results, "transformMapTrue"), "annotation").value!.includes("//# sourceMappingURL=data:application/json;base64,"));
  assert.equal(get(get(results, "badMode"), "annotation").ok, false);
  assert.equal(get(get(results, "badMode"), "annotation").code, "ERR_INVALID_ARG_VALUE");
  assert.equal(get(get(results, "badSourceMap"), "annotation").code, "ERR_INVALID_ARG_TYPE");
  assert.equal(get(get(results, "badSourceUrl"), "annotation").code, "ERR_INVALID_ARG_TYPE");

  const errors = r.errors as Record<string, Outcome>;
  const assertErr = (name: string, code: string, type = "TypeError") => {
    const e = get(errors, name);
    assert.equal(e.ok, false, name);
    assert.equal(e.code, code, `${name}: ${e.message}`);
    assert.equal(e.name, type, name);
  };
  assertErr("stripEnum", "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("stripConstEnum", "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("stripDefaultEnum", "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("stripNamespace", "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("stripParameterProperty", "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("stripAngleAssertion", "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("syntaxMissingInit", "ERR_INVALID_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("syntaxUnclosedBrace", "ERR_INVALID_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("syntaxUnexpectedToken", "ERR_INVALID_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("syntaxUnclosedString", "ERR_INVALID_TYPESCRIPT_SYNTAX", "SyntaxError");
  assertErr("syntaxBadType", "ERR_INVALID_TYPESCRIPT_SYNTAX", "SyntaxError");
  assert.equal(get(errors, "syntaxTransformBroken").ok, false);
  assert.equal(get(errors, "syntaxTransformBroken").code, "ERR_INVALID_TYPESCRIPT_SYNTAX");
  assert.equal(get(errors, "syntaxTransformBroken").name, "SyntaxError");
  assertErr("invalidModeNumber", "ERR_INVALID_ARG_VALUE");
  assertErr("invalidModeString", "ERR_INVALID_ARG_VALUE");
  assertErr("invalidModeNull", "ERR_INVALID_ARG_VALUE");
  assertErr("invalidSourceMapType", "ERR_INVALID_ARG_TYPE");
  assertErr("invalidSourceMapNull", "ERR_INVALID_ARG_TYPE");
  assertErr("sourceMapStripMode", "ERR_INVALID_ARG_VALUE");
  assertErr("sourceMapDefaultMode", "ERR_INVALID_ARG_VALUE");
  assert.equal(get(errors, "sourceMapStripExplicitFalse").ok, true);
  assertErr("invalidSourceUrlType", "ERR_INVALID_ARG_TYPE");
  assertErr("invalidSourceUrlNull", "ERR_INVALID_ARG_TYPE");
  assertErr("invalidOptionsNull", "ERR_INVALID_ARG_TYPE");
  assertErr("invalidOptionsString", "ERR_INVALID_ARG_TYPE");
  assertErr("invalidOptionsNumber", "ERR_INVALID_ARG_TYPE");
  assertErr("invalidOptionsArray", "ERR_INVALID_ARG_TYPE");
  assertErr("invalidSourceType", "ERR_INVALID_ARG_TYPE");
  assert.ok(get(errors, "invalidModeNumber").message?.includes("options.mode"), String(get(errors, "invalidModeNumber").message));
  assert.ok(get(errors, "invalidSourceMapType").message?.includes("options.sourceMap"), String(get(errors, "invalidSourceMapType").message));
  assert.ok(get(errors, "invalidSourceUrlType").message?.includes("options.sourceUrl"), String(get(errors, "invalidSourceUrlType").message));

  const transform = r.transformCases as Record<string, Outcome>;
  assert.equal(get(transform, "enum").ok, true);
  assert.equal(get(transform, "enum").value, "var Color = /*#__PURE__*/ function(Color) {\n    Color[Color[\"Red\"] = 0] = \"Red\";\n    Color[Color[\"Green\"] = 5] = \"Green\";\n    Color[Color[\"Blue\"] = 6] = \"Blue\";\n    return Color;\n}(Color || {});\nconst c = 5;\n");
  assert.equal(get(transform, "enumString").value, "var Dir = /*#__PURE__*/ function(Dir) {\n    Dir[\"Up\"] = \"UP\";\n    Dir[\"Down\"] = \"DOWN\";\n    return Dir;\n}(Dir || {});\nconst d = \"UP\";\n");
  assert.equal(get(transform, "enumConstInitializer").value, "const seed = 3;\nvar N = function(N) {\n    N[N[\"A\"] = 1] = \"A\";\n    N[N[\"B\"] = 2] = \"B\";\n    N[N[\"C\"] = seed] = \"C\";\n    return N;\n}(N || {});\nlet n = 2;\n");
  assert.equal(get(transform, "constEnum").value, "var Flag = /*#__PURE__*/ function(Flag) {\n    Flag[Flag[\"On\"] = 1] = \"On\";\n    Flag[Flag[\"Off\"] = 0] = \"Off\";\n    return Flag;\n}(Flag || {});\nlet f = 1;\n");
  assert.equal(get(transform, "enumExport").value, "export var Status = /*#__PURE__*/ function(Status) {\n    Status[Status[\"Ok\"] = 0] = \"Ok\";\n    Status[Status[\"Fail\"] = 1] = \"Fail\";\n    return Status;\n}({});\nconst s = 0;\n");
  assert.equal(get(transform, "namespace").value, "(function(NS) {\n    NS.a = 1;\n})(NS || (NS = {}));\nconst v = NS.a;\nvar NS;\n");
  assert.equal(get(transform, "namespaceNested").value, "(function(Outer) {\n    (function(Inner) {\n        Inner.k = 2;\n    })(Outer.Inner || (Outer.Inner = {}));\n})(Outer || (Outer = {}));\nconst v = Outer.Inner.k;\nvar Outer;\n");
  assert.equal(get(transform, "parameterProperty").value, "class Point {\n    x;\n    y;\n    constructor(x, y){\n        this.x = x;\n        this.y = y;\n    }\n}\nconst p = new Point(1, \"a\");\n");
  assert.equal(get(transform, "annotationOnly").value, "const x = 1;\nlet y = \"a\";\n");
  assert.equal(get(transform, "interfaceOnly").value, "const y = {\n    a: 1\n};\n");
  assert.equal(get(transform, "arrow").value, "const add = (a, b)=>a + b;\n");
  assert.equal(get(transform, "typeOnly").value, "const y = 1;\n");
  assert.equal(get(transform, "enumAndFunction").value, "function wrap(x) {\n    return x;\n}\nvar Kind = /*#__PURE__*/ function(Kind) {\n    Kind[Kind[\"A\"] = 0] = \"A\";\n    Kind[Kind[\"B\"] = 1] = \"B\";\n    return Kind;\n}(Kind || {});\nconst k = 1;\n");
  assert.equal(get(transform, "classImplements").value, "class Person {\n    name;\n    constructor(name){\n        this.name = name;\n    }\n}\n");
  assert.equal(get(transform, "enumInInterface").value, "var E = /*#__PURE__*/ function(E) {\n    E[E[\"One\"] = 1] = \"One\";\n    return E;\n}(E || {});\nconst w = {\n    e: 1\n};\n");
  assert.equal(get(transform, "unicode").value, "const name = \"你好\";\nvar 色 = /*#__PURE__*/ function(色) {\n    色[色[\"红\"] = 0] = \"红\";\n    色[色[\"蓝\"] = 1] = \"蓝\";\n    return 色;\n}(色 || {});\nconst c = 0;\n");
  assert.equal(get(transform, "noTypes").value, "const x = 1;\nconsole.log(x);\n");
  assert.equal(get(transform, "enum").code, undefined);

  interface MapEntry {code: string, decoded: {version?: unknown, sources?: unknown, names?: unknown, mappings?: unknown}}
  const decoded = r.decodedMaps as Record<string, MapEntry | null>;
  const enumMap = decoded["enum:map"]!;
  assert.ok(enumMap, "enum map decoded");
  assert.equal(enumMap.code, "var Color = /*#__PURE__*/ function(Color) {\n    Color[Color[\"Red\"] = 0] = \"Red\";\n    Color[Color[\"Green\"] = 5] = \"Green\";\n    Color[Color[\"Blue\"] = 6] = \"Blue\";\n    return Color;\n}(Color || {});\nconst c = 5;\n\n\n");
  assert.deepEqual(enumMap.decoded, {version: 3, sources: [""], names: [], mappings: "AAAA,IAAA,AAAK,+BAAA;;;;WAAA;EAAA;AACL,MAAM"});
  assert.equal(enumMap.decoded.version, 3);
  assert.deepEqual(enumMap.decoded.names, []);
  assert.deepEqual(decoded["enum"], null);
  const urlSources = decoded["enum:map:url"]!.decoded.sources as unknown[];
  assert.equal(urlSources[0], "https://cdn.test/in.ts");
  assert.equal(decoded["enum:map:url"]!.decoded.mappings, enumMap.decoded.mappings);
  const mappedArrow = decoded["arrow:map"]!;
  assert.equal(mappedArrow.code, "const add = (a, b)=>a + b;\n\n\n");
  assert.deepEqual(mappedArrow.decoded, {version: 3, sources: [""], names: [], mappings: "AAAA,MAAM,MAAM,CAAC,GAAW,IAAsB,IAAI"});
  const mappedNoTypes = decoded["noTypes:map"]!;
  assert.ok(mappedNoTypes, "map emitted even without TS features");
  assert.deepEqual(mappedNoTypes.decoded, {version: 3, sources: [""], names: [], mappings: "AAAA,MAAM,IAAI;AACV,QAAQ,GAAG,CAAC"});
  const mappedInterface = decoded["interfaceOnly:map"]!;
  assert.equal(mappedInterface.code, "const y = {\n    a: 1\n};\n\n\n");
  assert.deepEqual(mappedInterface.decoded, {version: 3, sources: [""], names: [], mappings: "AACA,MAAM,IAAO;IAAC,GAAG;AAAC"});
  for (const [name, value] of Object.entries(decoded)) {
    if (!value) continue;
    assert.equal(value.decoded.version, 3, name);
    assert.ok(Array.isArray(value.decoded.sources), name);
    assert.ok(typeof value.decoded.mappings === "string" && value.decoded.mappings.length > 0, name);
  }

  assert.equal(existsSync(file), true);
  const nat = run("native").packet;
  assert.deepEqual(nat.results, r.results);
  assert.deepEqual(nat.transformCases, r.transformCases);
  assert.deepEqual(nat.errors, r.errors);
  assert.deepEqual(nat.decodedMaps, r.decodedMaps);
  console.log(JSON.stringify({status: "PASS", sourceCases: sourceCases.length, transformCases: transformSourceCases.length}));
} finally {
  rmSync(work, {recursive: true, force: true});
}
