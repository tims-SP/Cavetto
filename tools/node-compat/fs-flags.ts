// Spec: docs/specs/node-compat.md. Virtual Linux flags, translated by node_files.
export const flags = Object.freeze({
  O_RDONLY: 0, O_WRONLY: 1, O_RDWR: 2, O_CREAT: 64, O_EXCL: 128,
  O_TRUNC: 512, O_APPEND: 1024, O_DSYNC: 4096, O_SYNC: 1052672,
});

const modes = new Map<string, number>();
for (const plus of ["", "+"]) {
  const read = plus ? flags.O_RDWR : flags.O_RDONLY;
  const write = (plus ? flags.O_RDWR : flags.O_WRONLY) | flags.O_CREAT;
  modes.set("r" + plus, read);
  for (const mode of ["rs", "sr"]) modes.set(mode + plus, read | flags.O_SYNC);
  for (const mode of ["w", "a"]) {
    const bits = write | (mode === "w" ? flags.O_TRUNC : flags.O_APPEND);
    modes.set(mode + plus, bits);
    modes.set(mode + "x" + plus, bits | flags.O_EXCL);
    modes.set("x" + mode + plus, bits | flags.O_EXCL);
  }
  for (const mode of ["as", "sa"]) modes.set(mode + plus, write | flags.O_APPEND | flags.O_SYNC);
}

export function stringToFlags(value: unknown): number {
  if (value == null) return flags.O_RDONLY;
  if (typeof value === "number" && Number.isSafeInteger(value)) return value;
  const bits = typeof value === "string" ? modes.get(value) : undefined;
  if (bits === undefined) throw Object.assign(new TypeError("The argument 'flags' is invalid. Received " + require("util").inspect(value)), {code: "ERR_INVALID_ARG_VALUE"});
  return bits;
}
