// Spec: docs/specs/node-compat.md
// The worker owns its SQLite connections. Binary results come back directly
// because workers have no access to the parent application's read queue.
type Reply = Uint8Array | {ok: unknown} | {error: string};
type Task = (request: string, input?: Uint8Array) => Reply;
const host = globalThis as typeof globalThis & {__cavettoNodeTask?: Task};
const task = host.__cavettoNodeTask;
delete host.__cavettoNodeTask;

export function taskSync(op: string, args: unknown[], input?: Uint8Array) {
  if (!task) throw new Error("Worker SQLite channel unavailable");
  const reply = task(JSON.stringify({id: 0, op, args, async: false}), input);
  if (reply instanceof Uint8Array) return reply;
  if ("error" in reply) {
    const code = /^([A-Z0-9_]+):/.exec(reply.error)?.[1] ?? "EIO";
    throw Object.assign(new Error(reply.error), {code});
  }
  return reply.ok;
}
