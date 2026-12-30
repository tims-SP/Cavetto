// Spec: docs/specs/node-compat.md
import {taskAsync, taskSync} from "./bridge.cjs";

function closeSlot(id: number) {
  try {
    taskSync("zlib.stream.close", [id]);
  } catch {
    // The task authority may have already released the generation.
  }
}
const collected = typeof FinalizationRegistry === "function" ? new FinalizationRegistry(closeSlot) : null;
const cancelled = () => Object.assign(new Error("Codec stream closed"), {code: "ECANCELED"});

type TrailingError = {error: string; consumed: number};
type WriteResult = Uint8Array | {bytes: Uint8Array; consumed: number} | TrailingError;
function rejectedTail(result: WriteResult): result is TrailingError {
  return Object.hasOwn(result, "error");
}

interface Options {
  method: string;
  resettable?: boolean;
  level?: number;
  maxOutputLength: number;
  dictionary?: Uint8Array;
  pledgedSrcSize?: number;
  rejectGarbageAfterEnd?: boolean;
  settings?: Record<string, number>;
}

// Both Node Transform and Web TransformStream serialize writes. The owner of
// the native slot is independent of the JS wrapper, which can be collected
// while a reader or writer is still consuming the stream.
export class NativeCodecStream {
  #id: number | undefined;
  #closed = false;
  #restart = false;
  #consumed = 0;
  #dictionary: Uint8Array | undefined;
  readonly #args: unknown[];

  constructor(options: Options) {
    const {method, level = -1, maxOutputLength, dictionary, pledgedSrcSize, rejectGarbageAfterEnd} = options;
    this.#args = [method, level, maxOutputLength, pledgedSrcSize, rejectGarbageAfterEnd, options.settings, options.resettable];
    this.#dictionary = dictionary;
  }

  get bytesWritten() { return this.#consumed; }
  get closed() { return this.#closed; }

  // The next write performs the reset on its worker. Repeated resets before
  // any input are a no-op and never allocate another native slot.
  reset() {
    if (this.#closed) throw cancelled();
    this.#restart = this.#id !== undefined;
  }

  #prepare(flag: number, keepMember: boolean) {
    if (this.#closed) throw cancelled();
    if (this.#id === undefined) {
      const id: number = taskSync("zlib.stream.open", this.#args, this.#dictionary);
      this.#id = id;
      this.#dictionary = undefined;
      collected?.register(this, id, this);
    }
    const restart = this.#restart;
    this.#restart = false;
    return [this.#id, flag, restart, keepMember];
  }

  #complete(result: WriteResult, finished: boolean): Uint8Array {
    if (this.#closed) throw cancelled();
    if (!(result instanceof Uint8Array)) {
      this.#consumed = result.consumed;
      if (rejectedTail(result)) {
        this.#release(true);
        throw Object.assign(new Error(result.error), {code: "ERR_TRAILING_JUNK_AFTER_STREAM_END"});
      }
      result = result.bytes;
    }
    if (finished) this.#release(true);
    return result;
  }

  // Synchronous convenience methods process the input with finishFlush.
  // Even a nonterminal finishFlush must release the slot before returning.
  finishSync(chunk: Uint8Array, flag: number): Uint8Array {
    try {
      const result = taskSync("zlib.stream.write", this.#prepare(flag, false), chunk);
      return this.#complete(result, flag === 2);
    } finally {
      this.close();
    }
  }

  async write(chunk: Uint8Array, flag: number, keepMember = false): Promise<Uint8Array> {
    try {
      const args = this.#prepare(flag, keepMember);
      const result: WriteResult = await taskAsync("zlib.stream.write", args, chunk);
      return this.#complete(result, flag === 2 && !keepMember);
    } catch (error) {
      this.close();
      throw error;
    }
  }

  close() {
    this.#release(false);
  }

  #release(finished: boolean) {
    this.#closed = true;
    this.#dictionary = undefined;
    if (this.#id === undefined) return;
    collected?.unregister(this);
    if (!finished) closeSlot(this.#id);
    this.#id = undefined;
  }
}
