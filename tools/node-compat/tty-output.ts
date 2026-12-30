// Spec: docs/specs/node-compat.md
// Installed only by native stdio after the operator's descriptor is checked.
// The guest's environment and writable stream properties cannot grant access.
export interface TerminalOutput {
  write(bytes: Uint8Array): void;
  size(): readonly [columns: number, rows: number] | null;
}
export let terminalOutput: TerminalOutput | undefined;
export function attachTerminal(output: TerminalOutput) {
  terminalOutput = output;
}

export function forcedColorDepth(value: string | undefined) {
  if (value === undefined) return undefined;
  if (value === "" || value === "true" || value === "1") return 4;
  if (value === "2") return 8;
  if (value === "3") return 24;
  return 1;
}

export function shouldColorize(stream: {isTTY?: unknown; getColorDepth?: () => unknown}): boolean {
  const forced = forcedColorDepth(process.env.FORCE_COLOR);
  if (forced !== undefined) return forced > 2;
  if (!stream.isTTY) return false;
  return typeof stream.getColorDepth !== "function" || Number(stream.getColorDepth()) > 2;
}
