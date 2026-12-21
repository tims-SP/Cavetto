// Spec: docs/specs/node-compat.md
// SIGINT tracing is opt-in and scoped to this realm. The host owns listener
// bookkeeping so that a traced process never installs a SIGINT handler itself.
import { rpc } from "./bridge.cjs";

type TraceUtil = typeof import("node:util");

export function installTrace(util: TraceUtil, proc: NodeJS.Process): void {
  let active = false;
  let watching = false;
  const report = (listening: boolean) => rpc("trace_sigint", active, listening);
  function onNewListener(event: string | symbol) {
    if (event === "SIGINT") report(true);
  }
  function onRemoveListener(event: string | symbol) {
    if (event === "SIGINT") report(proc.listenerCount("SIGINT") > 0);
  }

  function setTraceSigInt(enable: unknown): void {
    const next = Boolean(enable);
    // Do not install any process listeners in a shared host, even if the
    // application catches a denied request.
    rpc("trace_sigint", next, proc.listenerCount("SIGINT") > 0);
    active = next;
    if (!watching) {
      watching = true;
      proc.on("newListener", onNewListener);
      proc.on("removeListener", onRemoveListener);
    }
  }
  Object.defineProperty(setTraceSigInt, "name", {value: "setTraceSigInt", configurable: true});
  Object.defineProperty(util, "setTraceSigInt", {
    value: setTraceSigInt, writable: true, enumerable: true, configurable: true,
  });
}
