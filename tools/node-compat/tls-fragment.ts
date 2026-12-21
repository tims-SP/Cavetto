// Spec: docs/specs/node-compat.md
// Private per-socket plaintext fragment bound for TLS writes. The state lives
// in a module-level WeakMap so it is never observable as a socket property.
const bounds = new WeakMap<object, number>();

export function getMaxSendFragment(socket: object): number {
  return bounds.get(socket) ?? 0;
}

export function setMaxSendFragment(socket: object, size: number): void {
  // Node keeps the smallest accepted bound: a later larger request cannot
  // widen a socket that was already fragmented more tightly.
  const previous = bounds.get(socket);
  bounds.set(socket, previous === undefined ? size : Math.min(previous, size));
}
