// Drives a sequence of framework-generated dynamic operations inside the live GPUI window.
// Cycles through counter, theme attribute, window list slide, 1000-row keyed reorder, and collapse/restore.
if (typeof globalThis.__gpuiInteractiveDynamic !== "function") {
  throw Error("framework did not register __gpuiInteractiveDynamic");
}
const steps = [
  ["counter", 257],
  ["theme", "dark"],
  ["window", 41],
  ["reorder", null],
  ["collapse", null],
  ["theme", "light"],
  ["window", 40],
  ["counter", 256],
];
const idx = globalThis.__gpuiDynamicStepIndex || 0;
globalThis.__gpuiDynamicStepIndex = (idx + 1) % steps.length;
const [op, value] = steps[idx];
globalThis.__gpuiInteractiveDynamic(op, value);
op;
