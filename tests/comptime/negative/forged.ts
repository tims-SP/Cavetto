import { square } from "../positive/math.macro.ts";
const fake = Date.now() as CompileTime<number>;
export const bad = square(fake);
