import { twice } from "./helper.ts";
export const sine = (n: number) => Math.sin(n);
export const square = (n: number) => n * n;
export const now = () => Date.now();
export const random = () => Math.random();
export default (n: number) => twice(n);
export async function payload(n: number) {
  return { values: [n, await Promise.resolve(twice(n))], label: "macro-data" };
}
export function explode(): never { throw new Error("macro exception"); }
