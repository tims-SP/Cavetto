import double, { sine, square as sq, now, random, payload } from "./math.macro.ts";
const BASE = 5 * 2;
const ASSERTED = 3 as const;
export const results = {
  sin: sine(1),
  pow: comptime(() => Math.pow(2, 3)),
  timeFromModule: now(),
  timeFromInline: comptime(() => Date.now()),
  randomFromModule: random(),
  randomFromInline: comptime(() => Math.random()),
  nested: sq(sq(2)),
  scalar: sq(BASE),
  asserted: sq(ASSERTED),
  defaultImport: double(6),
  importedInCallback: comptime(() => [1, 2, 3].map(sq)),
  asyncData: await payload(9),
  asyncInline: comptime(async () => await Promise.resolve({ flag: true, data: [1, 2] })),
  loop: comptime(() => {
    let sum = 0;
    for (let i = 0; i < BASE; i++) sum += i;
    return sum;
  }),
  typed: comptime(() => { const n: number = 4; return n * 2; }),
  macroArgExpression: sq(Math.pow(2, 3)),
};
export function localShadow(sq: (n: number) => number) { return sq(3); }
