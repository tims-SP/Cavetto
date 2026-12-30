// Spec: docs/specs/node-compat.md
import { Duplex, Readable, Writable, finished } from 'node:stream';

function createAbortError(): Error {
  const err = new Error('The operation was aborted');
  err.name = 'AbortError';
  (err as NodeJS.ErrnoException).code = 'ABORT_ERR';
  return err;
}

export function installStreamDisposal(): void {
  // Writable.destroy also releases corked write callbacks on a Duplex.
  Object.defineProperty(Duplex.prototype, 'destroy', {
    value: Writable.prototype.destroy,
    writable: true,
    configurable: true,
  });

  for (const kind of [Readable, Writable]) {
    Object.defineProperty(kind.prototype, Symbol.asyncDispose, {
      value: async function (this: Readable | Writable) {
        let reason: Error | undefined;
        if (!this.destroyed) {
          const ended =
            kind === Readable
              ? (this as Readable).readableEnded
              : (this as Writable).writableFinished;
          reason = ended ? undefined : createAbortError();
          Reflect.apply(this.destroy, this, [reason ?? null]);
        }
        // A synchronous _destroy has settled before finished() subscribes.
        // The queued error event may carry a different error from the stored one.
        const closedError = this.closed ? this.errored : null;
        await new Promise<void>((resolve, reject) => {
          const cleanup = finished(this, (err) => {
            cleanup();
            const error = closedError ?? err;
            if (error && !(kind === Readable ? error === reason : error.name === 'AbortError')) reject(error);
            else resolve();
          });
        });
      },
      configurable: true,
      writable: true,
    });
  }
}
