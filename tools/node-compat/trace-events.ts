// Spec: docs/specs/node-compat.md
// A realm-local trace goes to diagnostic subscribers, never an ambient host file.
import {createHook} from "./async-hooks.cjs";
import {channel} from "./diagnostics.ts";

const enabled = new Map<string, number>();
const supported = new Set(["node", "node.async_hooks", "node.perf", "node.perf.usertiming", "node.perf.timerify"]);
function tracing(category: string) {
  return enabled.has(category) || enabled.has("node") || (category.startsWith("node.perf.") && enabled.has("node.perf"));
}
let dispatching = false;
function publish(category: string, message: unknown) {
  if (dispatching || !tracing(category)) return;
  dispatching = true;
  try { channel(category).publish(message); }
  finally { dispatching = false; }
}

const hook = createHook({
  init(id: number, type: string, triggerAsyncId: number) {
    publish("node.async_hooks", {event: "init", id, type, triggerAsyncId});
  },
  before(id: number) { publish("node.async_hooks", {event: "before", id}); },
  after(id: number) { publish("node.async_hooks", {event: "after", id}); },
  destroy(id: number) { publish("node.async_hooks", {event: "destroy", id}); },
});

export function recordPerformance(entry: {entryType: string; name: string; startTime: number; duration: number}) {
  const category = entry.entryType === "function" ? "node.perf.timerify" : "node.perf.usertiming";
  if (!tracing(category)) return;
  const {entryType, name, startTime, duration} = entry;
  publish(category, {entryType, name, startTime, duration});
}

export function getEnabledCategories(): string | undefined {
  return enabled.size ? Array.from(enabled.keys()).join(",") : undefined;
}

export function createTracing(options: {categories: readonly string[]}) {
  if (options === null || typeof options !== "object" || Array.isArray(options)) {
    throw Object.assign(new TypeError("Expected options object"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  const input = options.categories;
  if (!Array.isArray(input)) {
    throw Object.assign(new TypeError("Expected categories array"), {code: "ERR_INVALID_ARG_TYPE"});
  }
  const length = input.length;
  if (!length) {
    throw Object.assign(new TypeError("Expected a trace category"), {code: "ERR_TRACE_EVENTS_CATEGORY_REQUIRED"});
  }
  const categories: string[] = [];
  for (let index = 0; index < length; index++) {
    const item = input[index];
    if (typeof item !== "string") {
      throw Object.assign(new TypeError("Expected categories array"), {code: "ERR_INVALID_ARG_TYPE"});
    }
    categories.push(item);
  }
  if (categories.some(category => !supported.has(category))) {
    throw Object.assign(new Error("Trace provider unavailable for this category"), {code: "ENOTSUP"});
  }
  let active = false;
  return {
    get enabled() { return active; },
    get categories() { return categories.join(","); },
    enable() {
      if (active) return;
      const wasTracing = tracing("node.async_hooks");
      active = true;
      for (let i = 0; i < categories.length; i++) {
        const key = categories[i]!;
        enabled.set(key, (enabled.get(key) ?? 0) + 1);
      }
      if (!wasTracing && tracing("node.async_hooks")) hook.enable();
    },
    disable() {
      if (!active) return;
      const wasTracing = tracing("node.async_hooks");
      active = false;
      for (let i = 0; i < categories.length; i++) {
        const key = categories[i]!;
        const count = enabled.get(key) ?? 0;
        if (count <= 1) enabled.delete(key);
        else enabled.set(key, count - 1);
      }
      if (wasTracing && !tracing("node.async_hooks")) hook.disable();
    },
  };
}
