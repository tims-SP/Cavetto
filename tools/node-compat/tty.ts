// Spec: docs/specs/node-compat.md
// Cavetto uses virtual descriptors. No application descriptor is attached to a TTY.
export function isatty(_fd: unknown): boolean { return false; }

function rejectDescriptor(fd: number): never {
  if (!Number.isInteger(fd) || fd < 0 || fd > 0x7fffffff) {
    throw Object.assign(new RangeError("Invalid file descriptor"), {code: "ERR_INVALID_FD"});
  }
  throw Object.assign(new Error("No terminal attached"), {code: "ERR_TTY_INIT_FAILED"});
}
export class ReadStream {
  constructor(fd: number) { rejectDescriptor(fd); }
}
export class WriteStream {
  constructor(fd: number) { rejectDescriptor(fd); }
}
