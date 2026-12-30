// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

export interface LineHistoryOptions {
  history?: string[];
  historySize?: number;
  removeHistoryDuplicates?: boolean;
}

function validateArray(value: unknown, name: string): asserts value is string[] {
  if (!Array.isArray(value)) {
    throw Object.assign(new TypeError(`The "${name}" argument must be an instance of Array. Received ${received(value)}`), {code: "ERR_INVALID_ARG_TYPE"});
  }
}

function validateSize(value: unknown, name: string): asserts value is number {
  if (typeof value !== "number") {
    throw Object.assign(new TypeError(`The "${name}" argument must be of type number. Received ${received(value)}`), {code: "ERR_INVALID_ARG_TYPE"});
  }
  if (value < 0 || Number.isNaN(value)) {
    throw Object.assign(new RangeError(`The value of "${name}" is out of range. It must be >= 0. Received ${value}`), {code: "ERR_OUT_OF_RANGE"});
  }
}

export class LineHistory {
  history: string[];
  historyIndex = -1;
  historySize: number;
  removeHistoryDuplicates: boolean;

  constructor(options: LineHistoryOptions = {}) {
    const {history, historySize, removeHistoryDuplicates} = options;
    if (history !== undefined) validateArray(history, "history");
    if (historySize !== undefined) validateSize(historySize, "size");
    this.history = history ?? [];
    this.historySize = historySize ?? 30;
    this.removeHistoryDuplicates = removeHistoryDuplicates ?? false;
  }

  add(line: string, replaceFailed = false): boolean {
    if (!this.historySize || !line.trim()) return false;
    // History files are newest-first. A multiline command replaces its
    // unfinished predecessor and occupies one record in reverse line order.
    const multiline = line.includes("\n");
    if ((multiline && this.historyIndex === -1) || replaceFailed) this.history.shift();
    const normalized = multiline ? line.split("\n").reverse().join("\r") : line;
    if (this.history[0] !== normalized) {
      if (this.removeHistoryDuplicates) {
        const dupIndex = this.history.indexOf(normalized);
        if (dupIndex !== -1) this.history.splice(dupIndex, 1);
      }
      this.history.unshift(normalized);
      if (this.history.length > this.historySize) this.history.pop();
    }
    this.historyIndex = -1;
    return true;
  }

  navigate(direction: "up" | "down", line: string, prefix: string): string | undefined {
    const search = prefix || "";
    if (direction === "up") {
      if (this.history.length === 0 || this.historyIndex >= this.history.length) return undefined;
      let index = this.historyIndex + 1;
      while (index < this.history.length &&
        (!this.history[index]!.startsWith(search) || line === this.history[index])) {
        index++;
      }
      this.historyIndex = index;
      if (index === this.history.length) return search;
      return this.history[index]!.split("\r").reverse().join("\n");
    }
    if (this.historyIndex <= -1 || this.history.length === 0) return undefined;
    let index = this.historyIndex - 1;
    while (index >= 0 &&
      (!this.history[index]!.startsWith(search) || line === this.history[index])) {
      index--;
    }
    this.historyIndex = index;
    if (index === -1) return search;
    return this.history[index]!.split("\r").reverse().join("\n");
  }
}
