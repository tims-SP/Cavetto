import { CONFIG } from "../positive/constants.macro.ts";
import { objectTotal } from "../positive/math.macro.ts";
(CONFIG.nested as {count: number}).count = 9;
export function Invalid() { return <label>{objectTotal(CONFIG)}</label>; }
