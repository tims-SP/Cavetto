import { sum } from "../positive/math.macro.ts";
const data = comptime(() => [1, 2]);
(data as unknown as number[]).push(3);
export function Invalid() { return <label>{sum(data)}</label>; }
