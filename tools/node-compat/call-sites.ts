// Spec: docs/specs/node-compat.md
import {invalidType} from "./module-errors.ts";
import type {findSourceMap, getSourceMapsSupport} from "./source-map-cache.ts";
import {fileURLToPath} from "./url-helpers.ts";

type Frame = [string, number, string, number, number];
const host = globalThis as typeof globalThis & {
  __cavettoCallSites?: (count:number) => Frame[];
};
const capture = host.__cavettoCallSites;
delete host.__cavettoCallSites;

interface Maps {
  findSourceMap:typeof findSourceMap;
  getSourceMapsSupport:typeof getSourceMapsSupport;
}

let entry: {name:string; file:string; maps:Maps} | undefined;
export function installCallSites(name:string, file:string, maps:Maps) {
  entry = {name, file, maps};
}

function rangeError(value:number):never {
  const range = Number.isInteger(value) ? ">= 1 && <= 200" : "an integer";
  let shown = Object.is(value,-0) ? "-0" : String(value);
  if (Number.isInteger(value) && Math.abs(value) > 2 ** 32 && !shown.includes("e")) {
    shown = shown.replace(/\B(?=(\d{3})+(?!\d))/g,"_");
  }
  throw Object.assign(new RangeError('The value of "frameCount" is out of range. It must be '+range+'. Received '+shown),
    {code:"ERR_OUT_OF_RANGE"});
}

function mapFrames(frames:Frame[], applyMap:boolean, preserveName:boolean) {
  return frames.map(([functionName,id,file,lineNumber,columnNumber])=>{
    const scriptName = entry?.name === file ? entry.file : file;
    if (applyMap && entry?.name === file) {
      const row = entry.maps.findSourceMap(scriptName)?.findEntry(lineNumber-1,columnNumber-1);
      if (row?.originalSource && row.originalLine !== undefined && row.originalColumn !== undefined) {
        const column = row.originalColumn+1;
        let source = row.originalSource;
        if (preserveName && source.startsWith("file:")) {
          try { source = fileURLToPath(source); }
          catch {}
        }
        return Object.assign(Object.create(null), {
          functionName:preserveName ? functionName : row.name || functionName, scriptName:source,
          lineNumber:row.originalLine+1, column, columnNumber:column,
        });
      }
    }
    return Object.assign(Object.create(null), {
      functionName,scriptId:String(id),scriptName,lineNumber,columnNumber,column:columnNumber,
    });
  });
}

export function getCallSites(frameCount:unknown = 10, options?:unknown) {
  if (options === undefined && typeof frameCount === "object") {
    options = frameCount;
    frameCount = 10;
  }
  let sourceMap:unknown;
  if (options !== undefined) {
    if (!options || typeof options !== "object" || Array.isArray(options)) {
      throw invalidType("options","object",options);
    }
    sourceMap = (options as {sourceMap?:unknown}).sourceMap;
    if (sourceMap !== undefined && typeof sourceMap !== "boolean") {
      throw invalidType("options.sourceMap","boolean",sourceMap);
    }
  }
  if (typeof frameCount !== "number") throw invalidType("frameCount","number",frameCount);
  if (!Number.isInteger(frameCount) || frameCount < 1 || frameCount > 200) rangeError(frameCount);
  if (!capture) throw new Error("Missing native stack capture");
  const frames = capture(frameCount);
  const applyMap = typeof sourceMap === "boolean" ? sourceMap : !!entry?.maps.getSourceMapsSupport().enabled;
  return mapFrames(frames, applyMap, false);
}

export function getDiagnosticFrames() {
  if (!capture) throw new Error("Missing native stack capture");
  return mapFrames(capture(10), !!entry?.maps.getSourceMapsSupport().enabled, true);
}
