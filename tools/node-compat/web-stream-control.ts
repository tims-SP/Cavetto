// Spec: docs/specs/node-compat.md
import {watchAbort} from "./event-abort-listener.ts";

// Only a provider which observed the public controller can error the stream
// without cancelling a source, aborting a sink, or acquiring the user's lock.
const controls = new WeakMap<object, WebControl>();
export function webControl(stream: object) { return controls.get(stream); }

export class WebControl {
  #stop: ((error: Error) => void) | undefined;
  #listeners: Set<() => void> | undefined;
  #done = false;
  #terminal: {reason: unknown} | undefined;

  // Node's byte-readable hook deliberately does nothing on abort.
  constructor(stop?: (error: Error) => void) { this.#stop = stop; }

  bind<T extends object>(stream: T): T {
    controls.set(stream, this);
    return stream;
  }

  subscribe(signal: AbortSignal, abortError: (reason: unknown) => Error) {
    if (this.#done) return;
    if (signal.aborted) {
      this.#stop?.(abortError(signal.reason));
      return;
    }
    let dispose: (() => void) | undefined;
    let fired = false;
    const onAbort = () => {
      if (fired) return;
      fired = true;
      if (dispose) this.#listeners?.delete(dispose);
      this.#stop?.(abortError(signal.reason));
    };
    try {
      dispose = watchAbort(signal, onAbort);
      // An overridden addEventListener can abort before delegating to
      // the real signal or synchronously close the stream during the add.
      if (!fired && !this.#done && signal.aborted) onAbort();
      if (!fired && !this.#done) {
        (this.#listeners ??= new Set()).add(dispose);
        return;
      }
    } catch (error) {
      fired = true;
      try { dispose?.(); } catch { /* Preserve the registration error. */ }
      throw error;
    }
    dispose();
  }

  // Removing abort listeners alone does not prove how the stream ended.
  // Keep a result only when a public operation confirms EOF or failure.
  get terminal() { return this.#terminal; }

  settle(reason?: unknown) {
    if (this.#terminal) return;
    this.#terminal = {reason};
    this.complete();
  }

  complete() {
    if (this.#done) return;
    this.#done = true;
    this.#stop = undefined;
    const listeners = this.#listeners;
    this.#listeners = undefined;
    if (listeners) for (const dispose of listeners) {
      try { dispose(); }
      catch (error) { process.nextTick(() => { throw error; }); }
    }
  }
}
