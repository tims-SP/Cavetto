// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {SourceMap} from "./source-map.ts";
import {invalidType} from "./module-errors.ts";
import {fileURLToPath, pathToFileURL} from "./url-helpers.ts";

type Options = {nodeModules?:boolean; generatedCode?:boolean};
type EntryMap = {url:string; name:string; lengths:number[]};
type Payload = {sourceRoot?:string; sources?:string[]; mappings?:string; sections?:{map:Payload; offset:{line:number;column:number}}[]};

function settings(enabled:boolean, nodeModules:boolean, generatedCode:boolean) {
  return Object.freeze({__proto__:null, enabled, nodeModules, generatedCode});
}
let support = settings(false, false, false);
export function getSourceMapsSupport() {return support;}
export function setSourceMapsSupport(enabled:boolean, options:Options = {}) {
  if (typeof enabled !== "boolean") throw invalidType("enabled", "boolean", enabled);
  if (!options || typeof options !== "object" || Array.isArray(options)) throw invalidType("options", "object", options);
  const {nodeModules = false, generatedCode = false} = options;
  if (typeof nodeModules !== "boolean") throw invalidType("options.nodeModules", "boolean", nodeModules);
  if (typeof generatedCode !== "boolean") throw invalidType("options.generatedCode", "boolean", generatedCode);
  support = settings(enabled, nodeModules, generatedCode);
}
function setSourceMapsEnabled(enabled:boolean) {
  setSourceMapsSupport(enabled, {nodeModules:enabled, generatedCode:enabled});
}

function normalize(data:Payload, base:URL) {
  if (data.sections) {
    for (const section of data.sections) normalize(section.map, base);
    return;
  }
  if (!Array.isArray(data.sources)) throw new TypeError("Expected source map sources");
  data.sources = data.sources.map(source => {
    const file = (data.sourceRoot || "") + source;
    return file.startsWith("/") ? pathToFileURL(file).href : new URL(file, base).href;
  });
  data.sourceRoot = "";
}

let entry: {file:URL; metadata:EntryMap; map?:SourceMap|null} | undefined;
function load(file:URL, metadata:EntryMap) {
  const url = new URL(metadata.url, file);
  let text:string;
  if (url.protocol === "data:") {
    const comma = metadata.url.indexOf(",");
    const media = metadata.url.slice(5, comma);
    if (comma < 0 || media.split(";")[0] !== "application/json") return null;
    const encoded = decodeURIComponent(metadata.url.slice(comma+1));
    text = media.endsWith(";base64") ? Buffer.from(encoded, "base64").toString("utf8") : encoded;
  } else {
    if (url.protocol !== "file:") return null;
    const fs = process.getBuiltinModule("fs");
    if (!fs) return null;
    text = fs.readFileSync(fileURLToPath(url), "utf8");
  }
  const data = JSON.parse(text) as Payload;
  normalize(data, url.protocol === "data:" ? file : url);
  return new SourceMap(data, {lineLengths:metadata.lengths});
}

export function findSourceMap(sourceURL:unknown) {
  if (!entry || typeof sourceURL !== "string" || sourceURL.startsWith("node:")) return;
  try {
    const key = /^[a-z][\w+.\-]*:/i.test(sourceURL) ? sourceURL : pathToFileURL(sourceURL).href;
    if (entry.file.href !== key || (!support.nodeModules && key.includes("/node_modules/"))) return;
    if (entry.map === undefined) {
      entry.map = null;
      entry.map = load(entry.file, entry.metadata);
    }
    return entry.map ?? undefined;
  } catch {return;}
}

// The native engine emits name@artifact:line:column frames. Keep its getter
// and setter semantics and only translate frames belonging to this bundle.
function mapStacks(metadata:EntryMap, file:URL) {
  const descriptor = Object.getOwnPropertyDescriptor(Error.prototype, "stack");
  const native = descriptor?.get;
  if (!descriptor?.configurable || !native) return;
  Object.defineProperty(Error.prototype, "stack", {...descriptor, get() {
    const stack:unknown = native.call(this);
    if (!support.enabled || typeof stack !== "string") return stack;
    const map = findSourceMap(file.href);
    if (!map) return stack;
    return stack.replace(/@([^\n]+):(\d+):(\d+)$/gm, (frame, name:string, line:string, column:string) => {
      if (name !== metadata.name) return frame;
      const row = map.findEntry(Number(line)-1, Number(column)-1);
      if (!row.originalSource || row.originalLine === undefined || row.originalColumn === undefined) return frame;
      let source = row.originalSource;
      if (source.startsWith("file:")) {
        try {source = fileURLToPath(source);} catch {return frame;}
      }
      return "@"+source+":"+(row.originalLine+1)+":"+(row.originalColumn+1);
    });
  }});
}

export function installSourceMaps(metadata:EntryMap|null) {
  Object.defineProperty(process, "sourceMapsEnabled", {get:()=>support.enabled, enumerable:true, configurable:true});
  Object.assign(process, {setSourceMapsEnabled});
  if (!process.env.NODE_OPTIONS?.split(/\s+/).includes("--enable-source-maps")) return;
  setSourceMapsEnabled(true);
  if (!metadata) return;
  const file = pathToFileURL(process.argv[1] || "/app/index.js");
  entry = {file, metadata};
  mapStacks(metadata, file);
}
