import { defineMacro } from "../../../tools/define-macro.ts";
import { twice } from "./helper.ts";
export const sine = defineMacro((n: number) => Math.sin(n));
export const square = defineMacro((n: number) => n * n);
export const now = defineMacro(() => Date.now());
export const random = defineMacro(() => Math.random());
export default defineMacro((n: number) => twice(n));
export const payload = defineMacro(async (n: number) =>
  ({ values: [n, await Promise.resolve(twice(n))], label: "macro-data" }));
export const makeArray = defineMacro((n: number) => [n, n+1, n+2]);
export const sum = defineMacro((values: readonly number[]) => values.reduce((a,b) => a+b, 0));
export const makeObject = defineMacro((values: readonly number[]) =>
  ({ numbers: values.map(n => n*2), nested: { count: values.length } }));
export const objectTotal = defineMacro((value: { readonly numbers: readonly number[]; readonly nested: { readonly count: number } }) =>
  sum(value.numbers) + value.nested.count);
export function explode(): never { throw new Error("macro exception"); }
