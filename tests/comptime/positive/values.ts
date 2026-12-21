import { crossValues } from "./cross-values.ts";
import double, { sine, square as sq, now, random, payload, makeArray, sum, makeObject, objectTotal } from "./math.macro.ts";
const BASE = 5 * 2;
const ASSERTED = 3 as const;
const fromInline = comptime(() => [2, 3, 4]);
const fromMacro = makeArray(3);
const macroObject = makeObject(fromInline);
const alias = macroObject;
const inlineObject = comptime(() => ({ numbers: [7, 8], nested: { count: 2 } }));
const asyncValue = await payload(5);
const asyncInline = comptime(async () => ({ numbers: [1, 2], nested: { count: 2 } }));
const scalarFromMacro = sq(3);
const scalarFromInline = comptime(() => scalarFromMacro + 1);
export const results = {
  cross: crossValues,
  chains: {
    macroScalar: sq(scalarFromMacro),
    inlineScalar: sq(scalarFromInline),
    inlineArrayToMacro: sum(fromInline),
    macroArrayToMacro: sum(fromMacro),
    inlineArrayToInline: comptime(() => fromInline.reduce((a,b) => a+b,0)),
    macroArrayToInline: comptime(() => fromMacro.reduce((a,b) => a+b,0)),
    macroObjectToMacro: objectTotal(alias),
    macroObjectToInline: comptime(() => alias.nested.count),
    inlineObjectToMacro: objectTotal(inlineObject),
    inlineObjectToInline: comptime(() => inlineObject.numbers[0]),
    asyncMacroToMacro: sum(asyncValue.values),
    asyncInlineToMacro: objectTotal(asyncInline),
    nestedCalls: objectTotal(makeObject(makeArray(1))),
    scalarRead: fromInline.length,
  },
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
