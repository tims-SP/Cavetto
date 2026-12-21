import { defineConstant, defineMacro } from "../../../tools/define-macro.ts";
import { BUILD, DATA, CONFIG } from "./constants.macro.ts";
import { sum } from "./math.macro.ts";
export const FROM_MACRO = defineConstant(sum(DATA));
export const readBuild = defineMacro(() => BUILD);
export const readConfig = defineMacro(() => CONFIG.nested.count);
export const readData = defineMacro(() => sum(DATA));
