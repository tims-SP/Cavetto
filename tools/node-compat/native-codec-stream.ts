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

interface Options {
  method: string;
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
  #dictionary: Uint8Array | undefined;
  readonly #args: unknown[];

  constructor(options: Options) {
    const {method, level = -1, maxOutputLength, dictionary, pledgedSrcSize, rejectGarbageAfterEnd} = options;
    this.#args = [method, level, maxOutputLength, pledgedSrcSize, rejectGarbageAfterEnd, options.settings];
    this.#dictionary = dictionary;
  }

  async write(chunk: Uint8Array, flag: number): Promise<Uint8Array> {
    if (this.#closed) throw cancelled();
    try {
      if (this.#id === undefined) {
        const id: number = taskSync("zlib.stream.open", this.#args, this.#dictionary);
        this.#id = id;
        this.#dictionary = undefined;
        collected?.register(this, id, this);
      }
      const bytes: Uint8Array = await taskAsync("zlib.stream.write", [this.#id, flag], chunk);
      if (this.#closed) throw cancelled();
      if (flag === 2) this.#release(true);
      return bytes;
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
