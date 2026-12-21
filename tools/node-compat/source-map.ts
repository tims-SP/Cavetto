// Spec: docs/specs/node-compat.md
import {decode} from "@jridgewell/sourcemap-codec";
import {received} from "./argument-errors.ts";

type MapData = {
  sources?: string[];
  names?: string[];
  mappings?: string;
  sections?: {offset: {line:number; column:number}; map: MapData}[];
};
type Entry = {
  generatedLine: number; generatedColumn: number;
  originalSource: string | undefined; originalLine: number; originalColumn: number;
  name: string | undefined;
};

export class SourceMap {
  readonly #data: MapData;
  readonly #lengths: number[] | undefined;
  readonly #entries: Entry[] = [];
  constructor(payload: MapData, options?: {lineLengths?: number[]}) {
    if (!payload || typeof payload !== "object" || Array.isArray(payload)) {
      throw Object.assign(new TypeError('The "payload" argument must be of type object. Received '+received(payload)),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    this.#data = JSON.parse(JSON.stringify(payload));
    this.#lengths = options?.lineLengths?.slice();
    this.#add(this.#data,0,0);
  }
  get payload(): MapData {return JSON.parse(JSON.stringify(this.#data));}
  get lineLengths() {return this.#lengths?.slice();}
  #add(data: MapData,line: number,column: number) {
    if (data.sections) {
      for (const {offset,map} of data.sections)
        this.#add(map,line+offset.line,(offset.line ? 0 : column)+offset.column);
      return;
    }
    if (typeof data.mappings !== "string") throw new TypeError("Expected source map mappings");
    let nameIndex = 0, sourceIndex = 0, lastLine = 0, lastColumn = 0;
    for (const [i,segments] of decode(data.mappings).entries()) {
      for (const [start,source,originalLine,originalColumn,name] of segments) {
        sourceIndex = source ?? sourceIndex;
        nameIndex = name ?? nameIndex;
        lastLine = originalLine ?? lastLine;
        lastColumn = originalColumn ?? lastColumn;
        this.#entries.push({generatedLine:line+i,generatedColumn:start+(i === 0 ? column : 0),
          originalSource:data.sources?.[sourceIndex],
          originalLine:lastLine,originalColumn:lastColumn,
          name:data.names?.[nameIndex]});
      }
    }
  }
  findEntry(line: number,column: number): Partial<Entry> {
    let low = 0, high = this.#entries.length;
    while (low < high) {
      const middle = Math.floor((low+high)/2);
      const row = this.#entries[middle]!;
      if (row.generatedLine > line || (row.generatedLine === line && row.generatedColumn > column)) high = middle;
      else low = middle+1;
    }
    return {...this.#entries[low-1]};
  }
  findOrigin(line: number,column: number) {
    const row = this.findEntry(line-1,column-1);
    if (row.originalSource === undefined) return {};
    return {name:row.name, fileName:row.originalSource,
      lineNumber:line+row.originalLine!-row.generatedLine!,
      columnNumber:column+row.originalColumn!-row.generatedColumn!};
  }
}
