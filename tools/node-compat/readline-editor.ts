// Spec: docs/specs/node-compat.md
export class TerminalEditor {
  line = "";
  #cursor = 0;
  get cursor() { return this.#cursor; }
  set cursor(value: number) {
    const max = this.line.length;
    this.#cursor = value < 0 ? 0 : value > max ? max : Math.trunc(value);
  }
  reset(line = "") { this.line = line; this.#cursor = line.length; }
  insert(text: string) {
    const at = this.#cursor;
    this.line = this.line.slice(0, at) + text + this.line.slice(at);
    this.#cursor = at + text.length;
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
  #delete(a: number, b: number) {
    this.line = this.line.slice(0, a) + this.line.slice(b);
    this.#cursor = a;
  }
  edit(key: {name?: string; ctrl?: boolean; meta?: boolean}): boolean {
    const n = key.name, c = !!key.ctrl, m = !!key.meta, L = this.line.length;
    if (c && n === "a") { this.#cursor = 0; return true; }
    if (c && n === "e") { this.#cursor = L; return true; }
    if (c && n === "b") { this.#cursor = this.#step(this.#cursor, -1); return true; }
    if (c && n === "f") { this.#cursor = this.#step(this.#cursor, 1); return true; }
    if ((c && n === "left") || (m && n === "b")) { this.#cursor = this.#wordBackward(this.#cursor); return true; }
    if ((c && n === "right") || (m && n === "f")) { this.#cursor = this.#wordForward(this.#cursor); return true; }
    if (c && n === "u") { this.#delete(0, this.#cursor); return true; }
    if (c && n === "k") { this.#delete(this.#cursor, L); return true; }
    if ((c && n === "w") || ((c || m) && n === "backspace")) { this.#delete(this.#wordBackward(this.#cursor), this.#cursor); return true; }
    if ((m && n === "d") || ((c || m) && n === "delete")) { this.#delete(this.#cursor, this.#wordForward(this.#cursor)); return true; }
    if (c && n === "d") {
      if (!L) return false;
      this.#delete(this.#cursor, this.#step(this.#cursor, 1));
      return true;
    }
    if (n === "home") { this.#cursor = 0; return true; }
    if (n === "end") { this.#cursor = L; return true; }
    if (n === "left") { this.#cursor = this.#step(this.#cursor, -1); return true; }
    if (n === "right") { this.#cursor = this.#step(this.#cursor, 1); return true; }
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
