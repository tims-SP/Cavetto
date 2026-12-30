// Spec: docs/specs/node-compat.md
import type {ReadableByteStreamController} from "web-streams-polyfill";
import {invalidType} from "./module-errors.ts";
import {MAX, fail} from "./fs-write-args.cjs";

type Handle = {
  read(buffer: ArrayBufferView, offset: number, length: number): Promise<{bytesRead: number}>;
  close(): Promise<void>;
};
type Options = {type?: unknown; autoClose?: unknown};

// A FileHandle can create only one Web stream. Only its live source
// prevents a transfer. Descriptor access stays in the handle's own realm.
const sources = new WeakMap<object, (() => void) | null>();
export function activeFileStream(handle: object) { return !!sources.get(handle); }
export function stopFileStream(handle: object) { sources.get(handle)?.(); }

function invalid(state: string) {
  return Object.assign(new Error("Invalid state: The FileHandle is " + state), {code: "ERR_INVALID_STATE"});
}

export function fileWebStream(handle: Handle, options: Options, status: () => "closed" | "closing" | undefined) {
  const check = () => {
    const state = status();
    if (state) throw invalid(state);
  };
  check();
  if (sources.has(handle)) throw invalid("locked");
  sources.set(handle, null);
  if (!options || typeof options !== "object" || Array.isArray(options)) throw invalidType("options", "object", options);
  const {type = "bytes", autoClose = false} = options;
  if (typeof autoClose !== "boolean") throw invalidType("options.autoClose", "boolean", autoClose);
  if (type !== "bytes") process.emitWarning(
    'A non-"bytes" options.type has no effect. A byte-oriented steam is always created.',
    "ExperimentalWarning",
  );
  const {ReadableStream}: typeof import("./web-stream-constructors.ts") = require("./web-stream-constructors.ts");
  const read = handle.read.bind(handle);
  // Option getters and an overridden read accessor can close or move the handle.
  check();
  let ended = false;
  function release() {
    if (ended) return false;
    ended = true;
    sources.set(handle, null);
    return true;
  }
  // Close via the source, including when a reader holds the public lock.
  function finish(controller: ReadableByteStreamController) {
    if (!release()) return;
    try {
      const request = controller.byobRequest;
      controller.close();
      request?.respond(0);
    } catch (error) { controller.error(error); }
  }
  return new ReadableStream({
    type: "bytes", autoAllocateChunkSize: 16384,
    start(controller) {
      check();
      sources.set(handle, () => finish(controller));
    },
    async pull(controller) {
      if (ended) return;
      try {
        const request = controller.byobRequest;
        const target = request?.view;
        if (!request || !target) return;
        const count = Math.min(target.byteLength, MAX);
        const {bytesRead} = await read(target, 0, count);
        // Explicit close or cancellation can invalidate an in-flight BYOB view.
        if (ended) return;
        if (!Number.isSafeInteger(bytesRead) || bytesRead < 0 || bytesRead > count) {
          throw fail("invalid read count", "EIO");
        }
        if (bytesRead) {
          request.respond(bytesRead);
          return;
        }
        finish(controller);
      } catch (error) {
        if (!release()) return;
        controller.error(error);
      }
      if (autoClose) await handle.close();
    },
    async cancel() { if (release() && autoClose) await handle.close(); },
  });
}
