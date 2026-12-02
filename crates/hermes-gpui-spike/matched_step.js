// Drives a matched-mutation step through the active framework's reactive renderer
// inside the persistent Hermes runtime (identical initial node count, mutation types,
// mutation count, and ordering across Svelte and Solid).
if (typeof globalThis.__gpuiMatchedStep !== "function") {
  throw Error("framework did not register __gpuiMatchedStep");
}
const step = (globalThis.__gpuiMatchedStepIndex || 0) + 1;
globalThis.__gpuiMatchedStepIndex = step;
globalThis.__gpuiMatchedStep(step);
step;
