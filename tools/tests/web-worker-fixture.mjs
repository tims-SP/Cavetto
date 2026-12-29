// One void function and one memory at index zero in their respective sections.
export function workerWasm(startKind = 0, memoryKind = 2) {
  return Buffer.from([
    0, 97, 115, 109, 1, 0, 0, 0,
    1, 4, 1, 96, 0, 0, 3, 2, 1, 0, 5, 3, 1, 0, 1,
    7, 19, 2, 6, ...Buffer.from("memory"), memoryKind, 0, 6, ...Buffer.from("_start"), startKind, 0,
    10, 4, 1, 2, 0, 11,
  ]);
}
