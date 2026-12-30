// Spec: docs/specs/node-compat.md
const tapControls: Record<string, string> = {
  "\b": "b", "\f": "f", "\n": "n", "\r": "r", "\t": "t", "\v": "v",
};
export function tapEscape(text: string) {
  return text.replace(/[\b\f\n\r\t\v]/g, c => "\\" + tapControls[c])
    .replaceAll("\\", "\\\\").replaceAll("#", "\\#");
}

// Text reporters display the message only. Never inspect structured log data
// while formatting user output, as its getters may have side effects.
export function tapMessage(entry: {nesting?: number; message?: unknown; data?: unknown}) {
  return "    ".repeat(entry.nesting ?? 0) + "# " + tapEscape(String(entry.message));
}

// Test bodies may run concurrently. A later sibling can finish first, but
// its output must follow the complete subtree of each earlier sibling.
// Retain only formatted lines, never errors, contexts or structured log data.
type Write = (message: string, error?: string) => void;
type Slot = {active: boolean; done: boolean; lines: Parameters<Write>[]};
function print(message: string, error?: string) {
  if (error === undefined) console.log(message);
  else console.error(message, error);
}

export class TestOutput {
  readonly #slots = new Set<Slot>();
  constructor(readonly write: Write = print) {}

  child() {
    const slot: Slot = {active: !this.#slots.size, done: false, lines: []};
    this.#slots.add(slot);
    const output = new TestOutput((...line) => {
      if (slot.active) this.write(...line);
      else slot.lines.push(line);
    });
    const finish = () => {
      slot.done = true;
      if (!slot.active) return;
      for (const entry of this.#slots) {
        entry.active = true;
        if (entry.done) this.#slots.delete(entry);
        for (const line of entry.lines.splice(0)) this.write(...line);
        if (!entry.done) break;
      }
    };
    return {output, finish};
  }
}

export function failureText(error: unknown) {
  try { return String(error); }
  catch { return "Error: test code failed"; }
}
