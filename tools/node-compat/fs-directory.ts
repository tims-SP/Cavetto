// Spec: docs/specs/node-compat.md. The host supplies a bounded directory snapshot.
type Callback<T> = (error: unknown, value?: T) => void;

function complete<T>(promise: Promise<T>, callback?: Callback<T>) {
  if (callback === undefined) return promise;
  if (typeof callback !== "function") throw Object.assign(TypeError("callback required"), {code: "ERR_INVALID_ARG_TYPE"});
  promise.then(value => callback(null, value), error => callback(error));
}

export class Dir<T> {
  readonly path: string;
  #entries: T[] | undefined;
  #cursor = 0;

  constructor(path: string, entries: T[]) {
    this.path = path;
    this.#entries = entries;
  }

  #open() {
    if (!this.#entries) throw Object.assign(Error("Directory handle was closed"), {code: "ERR_DIR_CLOSED"});
    return this.#entries;
  }

  readSync() { return this.#open()[this.#cursor++] ?? null; }
  read(callback?: Callback<T | null>) {
    return complete(Promise.resolve().then(() => this.readSync()), callback);
  }
  closeSync() {
    this.#open();
    this.#entries = undefined;
  }
  close(callback?: Callback<void>) {
    return complete(Promise.resolve().then(() => this.closeSync()), callback);
  }
  async *[Symbol.asyncIterator]() {
    try {
      for (let next = this.readSync(); next !== null; next = this.readSync()) yield next;
    } finally {
      if (this.#entries) this.closeSync();
    }
  }
}
