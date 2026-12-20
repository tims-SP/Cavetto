// Spec: docs/specs/node-compat.md
function invalid(name: string): never {
  throw Object.assign(new TypeError("Invalid " + name), {code:"ERR_INVALID_ARG_TYPE"});
}

export function toUSVString(value: unknown) {
  return `${value}`.replace(/[\ud800-\udfff]/gu, "\ufffd");
}

// OSC strings end with BEL or ST. CSI accepts both numeric parameter separators.
const controls = /(?:\x1b\]|\x9d)[^\x07\x1b\x9c]*(?:\x07|\x1b\\|\x9c)|[\x1b\x9b][[\]()#;?]*[\d:;]*[\x20-\x2f]*[\x40-\x7e]/g;
export function stripVTControlCharacters(value: string) {
  if (typeof value !== "string") invalid("text");
  return value.replace(controls, "");
}

type StyleOptions = {validateStream?: boolean; stream?: {isTTY?: boolean; write?: unknown}};
type Code = [number|string,number];
const colors: Record<string,Code> = Object.assign(Object.create(null), {
  reset:[0,0],bold:[1,22],dim:[2,22],italic:[3,23],underline:[4,24],blink:[5,25],inverse:[7,27],
  hidden:[8,28],strikethrough:[9,29],doubleunderline:[21,24],framed:[51,54],overlined:[53,55],
});
for (const [i,color] of ["black","red","green","yellow","blue","magenta","cyan","white"].entries()) {
  const bg = "bg"+color[0]!.toUpperCase()+color.slice(1);
  colors[color]=[30+i,39];
  colors[bg]=[40+i,49];
  colors[color+"Bright"]=[90+i,39];
  colors[bg+"Bright"]=[100+i,49];
}
for (const [alias,color] of Object.entries({grey:"blackBright",gray:"blackBright",bgGrey:"bgBlackBright",
  bgGray:"bgBlackBright",faint:"dim",crossedout:"strikethrough",strikeThrough:"strikethrough",
  crossedOut:"strikethrough",conceal:"hidden",swapColors:"inverse",swapcolors:"inverse",doubleUnderline:"doubleunderline"}))
  colors[alias]=colors[color]!;
function lookup(style: string): Code {
  if (typeof style === "string") {
    if (colors[style]) return colors[style];
    if (/^#(?:[a-f\d]{3}|[a-f\d]{6})$/i.test(style)) {
      const hex = style.length === 4 ? style.slice(1).replace(/./g,"$&$&") : style.slice(1);
      const rgb = [0,2,4].map(i => parseInt(hex.slice(i,i+2),16));
      return ["38;2;"+rgb.join(";"),39];
    }
  }
  throw Object.assign(new TypeError("Invalid style"), {code:"ERR_INVALID_ARG_VALUE"});
}
export function styleText(format: string|string[], text: string, options: StyleOptions = {}) {
  if (typeof text !== "string") invalid("text");
  if (format === "none") return text;
  const styles = (Array.isArray(format) ? format : [format]).map(lookup);
  const {validateStream=true, stream=process.stdout} = options;
  if (typeof validateStream !== "boolean") invalid("validateStream");
  if (validateStream) {
    if (typeof stream?.write !== "function") invalid("stream");
    const env = process.env;
    if (env.FORCE_COLOR !== undefined ? ["0","false"].includes(env.FORCE_COLOR) :
      !stream.isTTY || env.NODE_DISABLE_COLORS || env.NO_COLOR || env.TERM === "dumb") return text;
  }
  for (const [start,end] of styles.reverse()) {
    const open = "\x1b["+start+"m", close = "\x1b["+end+"m";
    text = open + text.replaceAll(close, (token,offset) =>
      offset+token.length === text.length ? token : (end === 22 ? token : "")+open) + close;
  }
  return text;
}
