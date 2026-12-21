import { square, makeArray, payload } from "./math.macro.ts";
const primitive: CompileTime<number> = square(2);
const number: number = primitive;
const data: CompileTime<readonly number[]> = makeArray(number);
const asyncData: Promise<CompileTime<{ values: number[]; label: string }>> = payload(1);
const inline = comptime(() => ({ nested: { items: [1, 2] } }));
// @ts-expect-error A raw runtime number is not a branded result.
const fake: CompileTime<number> = Date.now();
// @ts-expect-error Arrays returned by macros are readonly.
data.push(3);
// @ts-expect-error Inline callback returns deeply readonly data.
inline.nested.items[0] = 4;
void [asyncData, fake];

import { DATA, CONFIG, SIZE } from "./constants.macro.ts";
const arrayConstant: CompileTime<readonly number[]> = DATA;
const scalarConstant: CompileTime<number> = SIZE;
// @ts-expect-error A cross-file constant is deeply readonly.
CONFIG.nested.count = 3;
// @ts-expect-error Cross-file arrays are readonly.
arrayConstant.push(7);
void scalarConstant;
