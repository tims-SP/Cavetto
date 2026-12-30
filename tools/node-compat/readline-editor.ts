// Spec: docs/specs/node-compat.md
export const editKey = Symbol("editKey");
export const submittedCursor = Symbol("submittedCursor");
export const commandErrored = Symbol("commandErrored");
export const continueLine = Symbol("continueLine");
export function completionPrefix(hits: string[]): string {
  let prefix: string | undefined;
  for (const hit of hits) {
    if (!hit) continue;
    if (prefix === undefined) { prefix = hit; continue; }
    let i = 0;
    while (i < prefix.length && prefix[i] === hit[i]) i++;
    prefix = prefix.slice(0, i);
    if (!prefix) break;
  }
  return prefix ?? "";
}

export class TerminalEditor {
  line = "";
  #cursor = 0;
  #undo: {line: string; cursor: number}[] = [];
  #redo: {line: string; cursor: number}[] = [];
  #kill: string[] = [];
  #yankStart = -1;
  #yankEnd = -1;
  #yankIndex = -1;
  get cursor() { return this.#cursor; }
  set cursor(value: number) {
    const max = this.line.length;
    this.#cursor = value < 0 ? 0 : value > max ? max : Math.trunc(value);
  }
  reset(line = "") {
    this.line = line;
    this.#cursor = line.length;
    this.#undo.length = 0;
    this.#redo.length = 0;
    this.#yankStart = -1;
    this.#yankEnd = -1;
    this.#yankIndex = -1;
  }
  #snapshot() {
    return { line: this.line, cursor: this.#cursor };
  }
  record() {
    this.#undo.push(this.#snapshot());
    if (this.#undo.length > 2048) this.#undo.shift();
    this.#redo.length = 0;
  }
  #restore(s: {line: string; cursor: number}) {
    this.line = s.line;
    this.#cursor = s.cursor < 0 ? 0 : s.cursor > s.line.length ? s.line.length : s.cursor;
  }
  insert(text: string) {
    if (!text.length) return;
    this.#resetYank();
    this.record();
    const at = this.#cursor;
    this.line = this.line.slice(0, at) + text + this.line.slice(at);
    this.#cursor = at + text.length;
  }
  replaceFromHistory(line: string) {
    // History navigation edits the current command. Keep its previous text
    // and cursor available to undo instead of resetting the editing session.
    this.record();
    this.#resetYank();
    this.line = line;
    this.#cursor = line.length;
  }
  replaceBeforeCursor(length: number, text: string) {
    const end = this.#cursor;
    const start = end - length;
    this.line = this.line.slice(0, start) + text + this.line.slice(end);
    this.#cursor = start + text.length;
  }
  #step(pos: number, dir: -1 | 1) {
    if (dir < 0) {
      if (pos <= 0) return 0;
      const code = this.line.charCodeAt(pos - 1);
      return pos - (code >= 0xdc00 && code <= 0xdfff && pos > 1 && (this.line.charCodeAt(pos - 2) >= 0xd800 && this.line.charCodeAt(pos - 2) <= 0xdbff) ? 2 : 1);
    }
    if (pos >= this.line.length) return this.line.length;
    const code = this.line.codePointAt(pos)!;
    return pos + (code > 0xffff ? 2 : 1);
  }
  #wordForward(pos: number) {
    const m = /^(?:\s+|[^\w\s]+|\w+)\s*/.exec(this.line.slice(pos));
    return pos + (m ? m[0].length : 0);
  }
  #wordBackward(pos: number) {
    const rev = Array.from(this.line.slice(0, pos)).reverse().join("");
    const m = /^\s*(?:[^\w\s]+|\w+)?/.exec(rev);
    return pos - (m ? m[0].length : 0);
  }
  #pushKill(text: string) {
    if (!text.length || text === this.#kill.at(-1)) return;
    this.#kill.push(text);
    if (this.#kill.length > 32) this.#kill.shift();
  }
  #delete(a: number, b: number, kill = false) {
    if (a === b) return;
    const removed = this.line.slice(a, b);
    this.record();
    if (kill) this.#pushKill(removed);
    this.line = this.line.slice(0, a) + this.line.slice(b);
    this.#cursor = a;
    this.#yankStart = -1;
    this.#yankEnd = -1;
    this.#yankIndex = -1;
  }
  #move(fn: () => void) {
    fn();
    this.#resetYank();
  }
  #resetYank() {
    this.#yankStart = -1;
    this.#yankEnd = -1;
    this.#yankIndex = -1;
  }
  #yank() {
    const text = this.#kill[this.#kill.length - 1];
    if (!text) return false;
    this.record();
    const at = this.#cursor;
    this.line = this.line.slice(0, at) + text + this.line.slice(at);
    this.#cursor = at + text.length;
    this.#yankStart = at;
    this.#yankEnd = this.#cursor;
    this.#yankIndex = this.#kill.length - 1;
    return true;
  }
  #yankPop() {
    if (this.#yankStart < 0 || this.#kill.length < 2) return false;
    let idx = this.#yankIndex - 1;
    if (idx < 0) idx = this.#kill.length - 1;
    this.#yankIndex = idx;
    const text = this.#kill[idx]!;
    this.line = this.line.slice(0, this.#yankStart) + text + this.line.slice(this.#yankEnd);
    this.#cursor = this.#yankStart + text.length;
    this.#yankEnd = this.#cursor;
    return true;
  }
  #undoOp() {
    const s = this.#undo.pop();
    if (!s) return false;
    this.#redo.push(this.#snapshot());
    if (this.#redo.length > 2048) this.#redo.shift();
    this.#restore(s);
    this.#resetYank();
    return true;
  }
  #redoOp() {
    const s = this.#redo.pop();
    if (!s) return false;
    this.#undo.push(this.#snapshot());
    if (this.#undo.length > 2048) this.#undo.shift();
    this.#restore(s);
    this.#resetYank();
    return true;
  }
  edit(key: {name?: string; ctrl?: boolean; meta?: boolean; shift?: boolean; sequence?: string}): boolean {
    const n = key.name, c = !!key.ctrl, m = !!key.meta, L = this.line.length;
    const seq = key.sequence;
    if (seq === "\x1F" || (c && n === "_")) { this.#undoOp(); return true; }
    if (seq === "\x1E") { this.#redoOp(); return true; }
    if (c && n === "y") { this.#yank(); return true; }
    if (m && n === "y") { this.#yankPop(); return true; }
    if (c && n === "a") { this.#move(() => { this.#cursor = 0; }); return true; }
    if (c && n === "e") { this.#move(() => { this.#cursor = L; }); return true; }
    if (c && n === "b") { this.#move(() => { this.#cursor = this.#step(this.#cursor, -1); }); return true; }
    if (c && n === "f") { this.#move(() => { this.#cursor = this.#step(this.#cursor, 1); }); return true; }
    if ((c && n === "left") || (m && n === "b")) { this.#move(() => { this.#cursor = this.#wordBackward(this.#cursor); }); return true; }
    if ((c && n === "right") || (m && n === "f")) { this.#move(() => { this.#cursor = this.#wordForward(this.#cursor); }); return true; }
    if (c && (n === "u" || (key.shift && n === "backspace"))) { this.#delete(0, this.#cursor, true); return true; }
    if (c && (n === "k" || (key.shift && n === "delete"))) { this.#delete(this.#cursor, L, true); return true; }
    if ((c && n === "w") || ((c || m) && n === "backspace")) { this.#delete(this.#wordBackward(this.#cursor), this.#cursor); return true; }
    if ((m && n === "d") || ((c || m) && n === "delete")) {
      const match = /^(?:\s+|\W+|\w+)\s*/.exec(this.line.slice(this.#cursor));
      if (match) this.#delete(this.#cursor, this.#cursor + match[0].length);
      return true;
    }
    if (c && n === "d") {
      if (!L) return false;
      this.#delete(this.#cursor, this.#step(this.#cursor, 1));
      return true;
    }
    if (n === "home") { this.#move(() => { this.#cursor = 0; }); return true; }
    if (n === "end") { this.#move(() => { this.#cursor = L; }); return true; }
    if (n === "left") { this.#move(() => { this.#cursor = this.#step(this.#cursor, -1); }); return true; }
    if (n === "right") { this.#move(() => { this.#cursor = this.#step(this.#cursor, 1); }); return true; }
    if (n === "backspace" || (c && n === "h")) {
      if (this.#cursor > 0) this.#delete(this.#step(this.#cursor, -1), this.#cursor);
      return true;
    }
    if (n === "delete") {
      if (this.#cursor < L) this.#delete(this.#cursor, this.#step(this.#cursor, 1));
      return true;
    }
    return false;
  }
}
