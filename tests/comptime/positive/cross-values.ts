import { BUILD, DATA, CONFIG, SIZE } from "./constants.macro.ts";
import { FROM_MACRO, readBuild, readConfig, readData } from "./cross.macro.ts";
import { sum, objectTotal, square } from "./math.macro.ts";
const alias = DATA;
export const crossValues = {
  direct: comptime(() => BUILD),
  indirect: readBuild(),
  array: sum(alias),
  object: objectTotal(CONFIG),
  scalar: square(SIZE),
  chained: square(FROM_MACRO),
  inline: comptime(() => CONFIG.numbers.map(n=>n+1)),
  indirectData: readData(),
  indirectObject: readConfig(),
  runtimeScalar: SIZE,
  runtimeProperty: DATA.length,
};
