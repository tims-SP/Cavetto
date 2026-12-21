// Spec: docs/specs/node-compat.md
// Installed only by native stdio after the operator's descriptor is checked.
// The guest's environment and writable stream properties cannot grant access.
export let terminalWrite: ((bytes: Uint8Array) => void) | undefined;
export function attachTerminal(write: (bytes: Uint8Array) => void) {
  terminalWrite = write;
}
