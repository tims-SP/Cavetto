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
