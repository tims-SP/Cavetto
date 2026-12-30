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

type WriteResult = Uint8Array | {bytes: Uint8Array; consumed: number};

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

  // The next write performs the reset on its worker. Repeated resets before
  // any input are a no-op and never allocate another native slot.
  reset() {
    if (this.#closed) throw cancelled();
    this.#restart = this.#id !== undefined;
  }

  async write(chunk: Uint8Array, flag: number, keepMember = false): Promise<Uint8Array> {
    if (this.#closed) throw cancelled();
    try {
      if (this.#id === undefined) {
        const id: number = taskSync("zlib.stream.open", this.#args, this.#dictionary);
        this.#id = id;
        this.#dictionary = undefined;
        collected?.register(this, id, this);
      }
      const restart = this.#restart;
      this.#restart = false;
      const result: WriteResult = await taskAsync("zlib.stream.write", [this.#id, flag, restart, keepMember], chunk);
      if (this.#closed) throw cancelled();
      if (flag === 2 && !keepMember) this.#release(true);
      if (result instanceof Uint8Array) return result;
      this.#consumed = result.consumed;
      return result.bytes;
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
