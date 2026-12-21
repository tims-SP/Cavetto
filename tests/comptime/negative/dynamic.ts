import { square } from "../positive/math.macro.ts";
export function invalid(n: number) { return square(n); }
Object.assign(globalThis, { invalid });
