// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import type {FileHandle} from "node:fs/promises";

type View = {history: string[]; historySize: number};

// A single provider descriptor pins the selected entry across chdir, rename
// and replacement. Every operation still passes through the file grant.
export class ReplHistoryFile {
  #file: FileHandle | undefined;
  #loaded = false;
  #closed = false;
  #writing = false;
  #finished: ((failed: boolean) => void) | undefined;
  #timer: NodeJS.Timeout | undefined;
  #pending: string[] | undefined;
  readonly #notify: (failed: boolean) => void;

  constructor(notify: (failed: boolean) => void) {
    this.#notify = notify;
  }

  async open(path: string | undefined, view: View) {
    try {
      const fs = process.getBuiltinModule("fs");
      const name = path ?? process.getBuiltinModule("os").homedir() + "/.node_repl_history";
      const flags = fs.constants.O_RDWR | fs.constants.O_CREAT;
      const file = await fs.promises.open(name, flags, 0o600);
      if (this.#closed) {
        await file.close();
        return;
      }
      this.#file = file;
      const data = await file.readFile("utf8");
      if (this.#closed) return;
      // Input may already contain commands submitted while the file opened.
      const {history, historySize} = view;
      if (data && history.length < historySize) {
        for (const line of data.split(/\r?\n+/, historySize)) {
          if (history.length >= historySize) break;
          history.push(line);
        }
      }
      if (history.length > historySize) history.splice(historySize);
      this.#loaded = true;
      this.#pending = history;
      await this.#flush();
    } catch {
      this.#failed();
    }
  }

  changed(history: string[]) {
    if (this.#closed || !this.#loaded) return;
    this.#pending = history;
    clearTimeout(this.#timer);
    this.#timer = undefined;
    try {
      this.#timer = setTimeout(() => {
        this.#timer = undefined;
        void this.#flush();
      }, 15);
    } catch {
      // A full timer queue must not strand the last history update.
      void this.#flush();
    }
  }

  get isFlushing() {
    return this.#writing || this.#pending !== undefined;
  }

  async #flush() {
    const file = this.#file;
    if (!file || this.#writing) return;
    this.#writing = true;
    let failed = false;
    try {
      // Coalesce input received during a write without overlapping writes.
      while (this.#pending && !this.#timer) {
        const lines = this.#pending;
        this.#pending = undefined;
        const data = Buffer.from(lines.join("\n"));
        let offset = 0;
        while (offset < data.length) {
          const {bytesWritten} = await file.write(data, offset, data.length - offset, offset);
          if (!bytesWritten) throw new Error("History write made no progress");
          offset += bytesWritten;
        }
        // Truncate only after the bounded provider has accepted the bytes.
        await file.truncate(offset);
      }
    } catch {
      failed = true;
      this.#failed();
      return;
    } finally {
      this.#writing = false;
      if (this.#closed) this.#release(failed);
    }
    if (!this.#closed && !this.#pending) process.nextTick(this.#notify, false);
  }

  #failed() {
    if (this.#closed) return;
    this.#pending = undefined;
    this.close();
    process.nextTick(this.#notify, true);
  }

  #release(failed = false) {
    const file = this.#file;
    const finished = this.#finished;
    this.#file = undefined;
    this.#finished = undefined;
    this.#pending = undefined;
    if (file) void file.close().catch(() => {});
    if (finished) process.nextTick(finished, failed);
  }

  close(finished?: (failed: boolean) => void) {
    if (this.#closed) return;
    this.#closed = true;
    this.#finished = finished;
    clearTimeout(this.#timer);
    this.#timer = undefined;
    if (this.#writing) return;
    if (this.#pending) void this.#flush();
    else this.#release();
  }
}
