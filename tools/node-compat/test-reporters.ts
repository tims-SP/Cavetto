// Spec: docs/specs/node-compat.md
import {Transform, type TransformCallback, type TransformOptions} from "node:stream";
import {relative} from "node:path";
import {inspect, type InspectOptions} from "node:util";

type Hit = {line:number; count:number; name?:string};
type CoverageFile = {
  path:string; functions:Hit[]; branches:Hit[]; lines:Hit[];
  totalFunctionCount:number; coveredFunctionCount:number;
  totalBranchCount:number; coveredBranchCount:number;
  totalLineCount:number; coveredLineCount:number;
};
type ReportError = Error & {failureType?:string;code?:string;actual?:unknown;expected?:unknown;operator?:string};
type Data = {
  name?:string; message?:string; nesting?:number; level?:string;
  testNumber?:number; count?:number;
  tests?:{name:string;file?:string;line?:number;column?:number;nesting?:number}[];
  skip?:boolean|string; todo?:boolean|string; expectFailure?:boolean|string;
  file?:string; line?:number; column?:number; classname?:string;
  details?:{duration_ms?:number; type?:string; passed_on_attempt?:number; error?:ReportError};
  summary?:{workingDirectory:string; files:CoverageFile[]};
};
type Entry = {type:string; data:Data};
type Source = Iterable<Entry> | AsyncIterable<Entry>;

function inspectReport(value:unknown, options:InspectOptions={}) {
  try { return inspect(value, options); }
  catch { return inspect(value, {...options,customInspect:false}); }
}

function title(data:Data, failed:boolean, showCause=false) {
  const {skip,todo,details} = data;
  let label = String(data.name);
  let icon = failed ? "✖" : "✔";
  if (details?.duration_ms) label += ` (${details.duration_ms}ms)`;
  if (details?.passed_on_attempt !== undefined) label += ` (passed on attempt ${details.passed_on_attempt})`;
  if (skip !== undefined) {
    icon = "﹣";
    label += " # " + (typeof skip==="string" && skip || "SKIP");
  } else if (todo !== undefined) {
    if (failed) icon = "⚠";
    label += " # " + (typeof todo==="string" && todo || "TODO");
  } else if (data.expectFailure !== undefined) label += " # EXPECTED FAILURE";
  const error = details?.error;
  if (showCause && error) {
    const detail = error.code === "ERR_TEST_FAILURE" ? error.cause : error;
    label += "\n  " + inspectReport(detail).replace(/\r?\n/g,"\n  ");
  }
  return icon + " " + label + "\n";
}

export async function* dot(source: Source) {
  const errors:Data[] = [];
  const diagnostics:string[] = [];
  let columns = 0;
  for await (const {type,data} of source) {
    if (type==="test:diagnostic" && data.level==="error") diagnostics.push("ℹ "+data.message+"\n");
    if (type!=="test:pass" && type!=="test:fail") continue;
    if (type==="test:fail") errors.push(data);
    yield type==="test:pass" ? "." : "X";
    if (++columns >= Math.max(process.stdout?.columns ?? 20,20)) {
      yield "\n";
      columns = 0;
    }
  }
  yield "\n";
  yield* diagnostics;
  if (errors.length) {
    yield "\nFailed tests:\n\n";
    for (const data of errors) yield title(data,true,true);
  }
}

class SpecReporter extends Transform {
  #pending: Data[] = [];
  #errors: Data[] = [];
  readonly #cwd = process.cwd();
  #failures() {
    if (!this.#errors.length) return "";
    const output = ["\n✖ failing tests:\n"];
    for (const data of this.#errors) {
      if (data.file) output.push(`test at ${relative(this.#cwd,data.file)}:${data.line}:${data.column}`);
      output.push(title(data,true,true));
    }
    this.#errors.length = 0;
    return output.join("\n");
  }
  constructor(options?:TransformOptions) { super({...options,writableObjectMode:true}); }
  #render({type,data}:Entry) {
    const indent = (item:Data) => "  ".repeat(item.nesting ?? 0);
    switch (type) {
      case "test:start": this.#pending.push(data); return;
      case "test:summary": return data.file === undefined ? this.#failures() : undefined;
      case "test:watch:restarted": return "\nRestarted at " + new Date().toLocaleString() + "\n";
      case "test:interrupted": {
        if (!data.tests?.length) return;
        const output = ["\nInterrupted while running:\n"];
        for (const test of data.tests) {
          const location = test.file ? ` (${relative(this.#cwd,test.file)}:${test.line}:${test.column})` : "";
          output.push(indent(test) + "⚠ " + test.name + location);
        }
        return output.join("\n") + "\n";
      }
      case "test:stdout":
      case "test:stderr": return data.message;
      case "test:log":
      case "test:diagnostic": return indent(data) + "ℹ " + data.message + "\n";
      case "test:coverage": {
        const summary = data.summary;
        if (!summary || !Array.isArray(summary.files)) return;
        const files = summary.files.filter(file=>file != null);
        type Metric = "Line" | "Branch" | "Function";
        const percent = (items:CoverageFile[],metric:Metric):string => {
          if (!items.length) return "-";
          let total = 0, covered = 0;
          for (const file of items) {
            const n = file[`total${metric}Count` as const];
            const h = file[`covered${metric}Count` as const];
            if (!Number.isSafeInteger(n) || !Number.isSafeInteger(h) || n<0 || h<0 || h>n) return "-";
            total += n;
            covered += h;
            if (!Number.isSafeInteger(total)) return "-";
          }
          return (total ? covered/total*100 : 100).toFixed(2);
        };
        const uncovered = (lines:Hit[]):string => {
          if (!Array.isArray(lines)) return "-";
          const numbers = lines.filter(hit=>hit?.count===0 && Number.isSafeInteger(hit.line) && hit.line>0)
            .map(hit=>hit.line).sort((a,b)=>a-b);
          const ranges:string[] = [];
          let start = 0, end = 0;
          for (const line of numbers) {
            if (line===end) continue;
            if (!start || line!==end+1) {
              if (start) ranges.push(start===end ? String(start) : `${start}-${end}`);
              start = line;
            }
            end = line;
          }
          if (start) ranges.push(start===end ? String(start) : `${start}-${end}`);
          return ranges.join(", ");
        };
        const names = files.map(file=>file.path && summary.workingDirectory ? relative(summary.workingDirectory,file.path) || "-" : file.path || "-");
        const width = names.reduce((n,name)=>Math.max(n,Math.min(name.length,80)),"all files".length);
        const depth = data.nesting ?? 0;
        const prefix = "  ".repeat(Number.isSafeInteger(depth) ? Math.min(32,Math.max(0,depth)) : 0) + "ℹ ";
        const row = (name:string,line:string,branch:string,fn:string,missing:string) =>
          prefix + [name.padEnd(width),line.padStart(6),branch.padStart(8),fn.padStart(7),missing].join(" | ").trimEnd() + "\n";
        const values = (name:string,items:CoverageFile[],missing:string) =>
          row(name,percent(items,"Line"),percent(items,"Branch"),percent(items,"Function"),missing);
        const out = [prefix+"start of coverage report\n",row("file","line %","branch %","funcs %","uncovered lines")];
        files.forEach((file,i)=>out.push(values(names[i] ?? "-",[file],uncovered(file.lines))));
        out.push(values("all files",files,""),prefix+"end of coverage report\n");
        return out.join("");
      }
      case "test:fail":
      case "test:pass": {
        if (type==="test:fail" && data.details?.error?.failureType!=="subtestsFailed") this.#errors.push(data);
        // Print the parent headings only when the first child finishes.
        this.#pending.pop();
        const headings = this.#pending.map(item=>indent(item)+"▶ "+item.name+"\n").join("");
        this.#pending.length = 0;
        return headings + indent(data) + title(data,type==="test:fail");
      }
    }
  }
  override _transform(event:Entry, _encoding:BufferEncoding, done:TransformCallback) {
    let text:string | undefined;
    try { text=this.#render(event); } catch (e) { done(e as Error); return; }
    done(null,text);
  }
  override _flush(done:TransformCallback) {
    let text:string;
    try { text=this.#failures(); } catch (e) { done(e as Error); return; }
    done(null,text);
  }
}
export function spec(options:TransformOptions={}) { return new SpecReporter(options); }

function coverageRecord(file:CoverageFile, directory:string) {
  const out = ["SF:"+relative(directory,file.path)];
  const names = file.functions.map((fn,i)=>fn.name || "anonymous_"+i);
  file.functions.forEach((fn,i)=>out.push(`FN:${fn.line},${names[i]}`));
  file.functions.forEach((fn,i)=>out.push(`FNDA:${fn.count},${names[i]}`));
  out.push("FNF:"+file.totalFunctionCount,"FNH:"+file.coveredFunctionCount);
  file.branches.forEach((branch,i)=>out.push(`BRDA:${branch.line},${i},0,${branch.count}`));
  out.push("BRF:"+file.totalBranchCount,"BRH:"+file.coveredBranchCount);
  for (const hit of file.lines.toSorted((a,b)=>a.line-b.line)) out.push(`DA:${hit.line},${hit.count}`);
  out.push("LH:"+file.coveredLineCount,"LF:"+file.totalLineCount,"end_of_record");
  return out.join("\n")+"\n";
}
class LcovReporter extends Transform {
  constructor(options?:TransformOptions) { super({...options,writableObjectMode:true}); }
  override _transform({type,data}:Entry, _encoding:BufferEncoding, done:TransformCallback) {
    if (type!=="test:coverage") return done();
    let text:string;
    try {
      if (!data.summary) throw new TypeError("Missing coverage summary");
      const {files,workingDirectory} = data.summary;
      text = "TN:\n"+files.map(file=>coverageRecord(file,workingDirectory)).join("");
    } catch (e) { done(e as Error); return; }
    done(null,text);
  }
}
export function lcov(options:TransformOptions={}) { return new LcovReporter(options); }

function content(value:string) {
  return value.replace(/&(?!(?:#\d{1,7};))/g,"&amp;").replaceAll("<","&lt;");
}
function attribute(value:unknown) {
  return content(String(value)).replaceAll('"',"&quot;").replaceAll("\n","&#10;");
}
type Suite = {name:string; depth:number; children:string[]; tests:number; failed:number; skipped:number};
function suite(data:Data):Suite {
  return {name:String(data.name),depth:data.nesting??0,children:[],tests:0,failed:0,skipped:0};
}
function renderSuite(node:Suite, data:Data, failure:boolean) {
  const {details,file,skip,todo} = data;
  const duration = details?.duration_ms ?? 0;
  const indent = "\t".repeat(node.depth+1);
  const tag = node.tests ? "testsuite" : "testcase";
  let attrs = `name="${attribute(node.name)}" time="${(duration/1000).toFixed(6)}"`;
  if (node.tests) {
    const start = new Date(Date.now()-duration).toISOString();
    const hostname = require("./optional.cjs").os.hostname() as string;
    attrs += ` disabled="0" errors="0" tests="${node.tests}" failures="${node.failed}" skipped="${node.skipped}"`;
    attrs += ` timestamp="${start}" hostname="${attribute(hostname)}"`;
  } else {
    attrs += ` classname="${attribute(data.classname ?? "test")}"`;
    if (file) attrs += ` file="${attribute(file)}"`;
    for (const [type,reason] of [["skipped",skip],["todo",todo]] as const) {
      if (reason) {
        node.skipped = 1;
        node.children.push(`${indent}\t<skipped type="${type}" message="${attribute(reason)}"/>\n`);
      }
    }
    if (failure) {
      node.failed = 1;
      const error = details?.error;
      const message = error?.message ?? "";
      attrs += ` failure="${attribute(message)}"`;
      const type = attribute(error?.failureType || error?.code);
      const trace = content(inspectReport(error,{colors:false,breakLength:Infinity})).replaceAll("]]>","]]&gt;");
      node.children.push(`${indent}\t<failure type="${type}" message="${attribute(message.trim())}">\n${trace}\n${indent}\t</failure>\n`);
    }
  }
  const opening = indent+"<"+tag+" "+attrs;
  return node.children.length ? opening+">\n"+node.children.join("")+indent+"</"+tag+">\n" : opening+"/>\n";
}

async function* junitReporter(source:Source) {
  yield '<?xml version="1.0" encoding="utf-8"?>\n';
  yield "<testsuites>\n";
  const stack:Suite[] = [];
  const roots:string[] = [];
  for await (const {type,data} of source) {
    if (type==="test:start") stack.push(suite(data));
    if (type==="test:diagnostic" || type==="test:log") {
      const comment = String(data.message).replaceAll("--","&#45;&#45;");
      (stack.at(-1)?.children ?? roots).push("\t".repeat((data.nesting??0)+1)+"<!-- "+comment+" -->\n");
    }
    if (type!=="test:pass" && type!=="test:fail") continue;
    const active = stack.at(-1);
    const node = active && active.name===data.name && active.depth===(data.nesting??0) ? stack.pop()! : suite(data);
    const text = renderSuite(node,data,type==="test:fail");
    const parent = stack.at(-1);
    if (parent) {
      parent.children.push(text);
      parent.tests++;
      if (node.failed) parent.failed++;
      if (node.skipped) parent.skipped++;
    } else roots.push(text);
  }
  yield* roots;
  yield "</testsuites>\n";
}
export {junitReporter as junit};

const tapControls: Record<string, string> = {
  "\b": "b", "\f": "f", "\n": "n", "\r": "r", "\t": "t", "\v": "v",
};
function tapEscape(text: string) {
  return text.replace(/[\b\f\n\r\t\v]/g, c => "\\" + tapControls[c])
    .replaceAll("\\", "\\\\").replaceAll("#", "\\#");
}

function tapDirective(data: Data) {
  const {skip, todo, expectFailure} = data;
  const reason = skip ?? todo ?? expectFailure;
  if (reason === undefined) return "";
  const kind = skip !== undefined ? "SKIP" : todo !== undefined ? "TODO" : "EXPECTED FAILURE";
  const detail = typeof reason === "string" && (reason || kind === "EXPECTED FAILURE") ? " " + tapEscape(reason) : "";
  return " # " + kind + detail;
}

function tapField(indent: string, name: string, value: unknown, seen = new Set<object>()): string {
  if (value === undefined) return "";
  const key = indent + name + ":";
  if (value === null) return key + " ~\n";
  if (typeof value === "object") {
    if (seen.has(value)) return key + " <Circular>\n";
    const date = value instanceof Date ? " " + value.toISOString() : "";
    return key + date + "\n" + tapFields(indent + "  ", value, seen);
  }
  if (typeof value === "string" && value.includes("\n")) {
    return key + " |-\n" + value.split(/\r?\n/).map(line => indent + "  " + line + "\n").join("");
  }
  return key + " " + inspectReport(value, {colors:false,breakLength:Infinity}) + "\n";
}

const wrappedFailures = new Set(["testCodeFailure", "hookFailed", "uncaughtException", "unhandledRejection"]);
function tapFields(indent: string, value: object, seen: Set<object>): string {
  seen.add(value);
  let output = "";
  for (const key of Object.keys(value)) {
    if (value instanceof Error && (key === "cause" || key === "code")) continue;
    const field = Object.getOwnPropertyDescriptor(value, key);
    if (field && "value" in field) output += tapField(indent, key, field.value, seen);
  }
  if (!(value instanceof Error)) return output;

  const error = value as ReportError;
  const cause = error.code === "ERR_TEST_FAILURE" && wrappedFailures.has(error.failureType ?? "") &&
    error.cause !== null && typeof error.cause === "object" ? error.cause as Partial<ReportError> : undefined;
  const code = cause?.code ?? error.code;
  const name = cause?.name ?? error.name;
  output += tapField(indent, "error", cause?.message ?? error.message ?? "<unknown error>");
  if (code) output += tapField(indent, "code", code);
  if (name && name !== "Error") output += tapField(indent, "name", name);
  const assertion = cause && "actual" in cause && "expected" in cause ? cause : error;
  if ("actual" in assertion && "expected" in assertion) {
    output += tapField(indent, "expected", assertion.expected, new Set(seen));
    output += tapField(indent, "actual", assertion.actual, new Set(seen));
    const operator = assertion.operator ?? error.operator;
    if (operator) output += tapField(indent, "operator", operator);
  }
  const stack = cause?.stack ?? error.stack;
  const frames = typeof stack === "string" ? stack.split(/\r?\n/).filter(line => /^    at ./.test(line)) : [];
  if (frames.length) {
    output += indent + "stack: |-\n" + frames.map(line => indent + "  " + line.slice(7) + "\n").join("");
  }
  return output;
}

function tapDetails(indent: string, data: Data, failed: boolean) {
  const {details, file, line, column} = data;
  let output = indent + "---\n";
  output += tapField(indent, "duration_ms", details?.duration_ms);
  output += tapField(indent, "type", details?.type);
  if (failed && file) output += tapField(indent, "location", file + ":" + line + ":" + column);
  if (details?.error) output += tapFields(indent, details.error, new Set());
  return output + indent + "...\n";
}

export async function* tap(source: Source) {
  yield "TAP version 13\n";
  for await (const {type, data} of source) {
    const indent = "    ".repeat(data.nesting ?? 0);
    switch (type) {
      case "test:plan":
        yield indent + "1.." + data.count + "\n";
        break;
      case "test:start":
        yield indent + "# Subtest: " + tapEscape(String(data.name)) + "\n";
        break;
      case "test:log":
      case "test:diagnostic":
        yield indent + "# " + tapEscape(String(data.message)) + "\n";
        break;
      case "test:stdout":
      case "test:stderr":
        for (const line of String(data.message).split(/\r?\n/)) {
          if (line) yield "# " + tapEscape(line) + "\n";
        }
        break;
      case "test:interrupted":
        for (const test of data.tests ?? []) {
          const location = test.file ? " at " + test.file + ":" + test.line + ":" + test.column : "";
          yield "# " + tapEscape("Interrupted while running: " + test.name + location) + "\n";
        }
        break;
      case "test:pass":
      case "test:fail": {
        const status = type === "test:pass" ? "ok " : "not ok ";
        const title = data.name ? " - " + tapEscape(data.name) : "";
        yield indent + status + data.testNumber + title + tapDirective(data) + "\n";
        yield tapDetails(indent + "  ", data, type === "test:fail");
        break;
      }
    }
  }
}
