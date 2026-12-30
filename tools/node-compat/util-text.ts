// Spec: docs/specs/node-compat.md
import {inspect} from "node:util";
import {shouldColorize} from "./tty-output.ts";
import {received} from "./argument-errors.ts";

function invalidType(argument: string, value: unknown): never {
  throw Object.assign(new TypeError('The "' + argument + '" argument must be of type string. Received ' + received(value)),
    {code: "ERR_INVALID_ARG_TYPE"});
}

function optionError(value: unknown): never {
  throw Object.assign(new TypeError('The "options" argument must be of type object. Received ' + received(value)),
    {code: "ERR_INVALID_ARG_TYPE"});
}

function booleanError(value: unknown): never {
  throw Object.assign(new TypeError('The "options.validateStream" property must be of type boolean. Received ' +
    received(value)), {code: "ERR_INVALID_ARG_TYPE"});
}

function streamError(value: unknown): never {
  throw Object.assign(new TypeError('The "stream" argument must be an instance of ReadableStream, WritableStream, ' +
    "or Stream. Received " + received(value)), {code: "ERR_INVALID_ARG_TYPE"});
}

export function toUSVString(value: unknown) {
  return `${value}`.replace(/[\ud800-\udfff]/gu, "\ufffd");
}

// OSC strings end with BEL or ST. CSI accepts both numeric parameter separators.
// Keep the final byte set narrow: ESC followed by ordinary text is also user input.
const controls = /(?:\x1b\]|\x9d)(?:[^\x07\x1b\x9c]|\x1b(?!\\))*(?:\x07|\x1b\\|\x9c)|[\x1b\x9b][[\]()#?]*(?:\d{0,5}[:;])*\d{0,4}(?:\d[<=>A-PR-TZcf-nq-uy~]|[0-9<=>A-PR-TZcf-nq-uy~])/g;
export function stripVTControlCharacters(value: string) {
  if (typeof value !== "string") invalidType("str", value);
  return value.replace(controls, "");
}
Object.defineProperty(stripVTControlCharacters, "name", {value: "stripVTControlCharacters"});

type StyleOptions = {validateStream?: boolean; stream?: unknown};
type Code = [number|string, number, boolean?];
const styleNames: string[] = [
  "reset", "bold", "dim", "italic", "underline", "blink", "inverse", "hidden", "strikethrough",
  "doubleunderline", "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
  "bgBlack", "bgRed", "bgGreen", "bgYellow", "bgBlue", "bgMagenta", "bgCyan", "bgWhite",
  "framed", "overlined", "gray", "redBright", "greenBright", "yellowBright", "blueBright",
  "magentaBright", "cyanBright", "whiteBright", "bgGray", "bgRedBright", "bgGreenBright",
  "bgYellowBright", "bgBlueBright", "bgMagentaBright", "bgCyanBright", "bgWhiteBright",
  "grey", "blackBright", "bgGrey", "bgBlackBright", "faint", "crossedout", "strikeThrough",
  "crossedOut", "conceal", "swapColors", "swapcolors", "doubleUnderline",
];
const colors: Record<string, Code> = Object.create(null);
Object.assign(colors, {
  reset: [0, 0], bold: [1, 22, true], dim: [2, 22, true], italic: [3, 23], underline: [4, 24], blink: [5, 25],
  inverse: [7, 27], hidden: [8, 28], strikethrough: [9, 29], doubleunderline: [21, 24],
  framed: [51, 54], overlined: [53, 55],
});
for (const [i, color] of ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"].entries()) {
  const bright = color === "black" ? "gray" : color + "Bright";
  const bg = "bg" + color[0]!.toUpperCase() + color.slice(1);
  colors[color] = [30 + i, 39];
  colors[bg] = [40 + i, 49];
  colors[bright] = [90 + i, 39];
  colors["bg" + bright[0]!.toUpperCase() + bright.slice(1)] = [100 + i, 49];
}
for (const [alias, color] of Object.entries({
  grey: "gray", bgGrey: "bgGray", blackBright: "gray", bgBlackBright: "bgGray", faint: "dim",
  crossedout: "strikethrough", strikeThrough: "strikethrough", crossedOut: "strikethrough",
  conceal: "hidden", swapColors: "inverse", swapcolors: "inverse", doubleUnderline: "doubleunderline",
})) colors[alias] = colors[color]!;

const hexPattern = /^#([a-f\d]{3}|[a-f\d]{6})$/i;
function invalidStyle(value: unknown): never {
  throw Object.assign(new TypeError("The argument 'format' must be one of: " +
    styleNames.map(name => "'" + name + "'").join(", ") + ". Received " + inspect(value)),
    {code: "ERR_INVALID_ARG_VALUE"});
}
function invalidHex(value: unknown): never {
  throw Object.assign(new TypeError("The argument 'format' must be a valid hex color (#RGB or #RRGGBB). Received " +
    inspect(value)), {code: "ERR_INVALID_ARG_VALUE"});
}

const hexClose = "\x1b[39m";
function hexOpen(style: string) {
  const hex = style.length === 4 ? style.slice(1).replace(/./g, "$&$&") : style.slice(1);
  const rgb = [0, 2, 4].map(i => parseInt(hex.slice(i, i + 2), 16));
  return "\x1b[38;2;" + rgb.join(";") + "m";
}

function replaceClose(text: string, open: string, close: string, keepClose?: boolean) {
  if (!text.includes(close)) return text;
  let out = "";
  let last = 0;
  for (let index = text.indexOf(close); index !== -1; index = text.indexOf(close, last)) {
    out += text.slice(last, index);
    const atEnd = index + close.length === text.length;
    out += atEnd ? close : (keepClose ? close : "") + open;
    last = index + close.length;
  }
  return out + text.slice(last);
}

type StreamCheck = (stream: unknown) => boolean;
const {isNodeStream, isReadableStream, isWritableStream}: {
  isNodeStream: StreamCheck; isReadableStream: StreamCheck; isWritableStream: StreamCheck;
} = require("readable-stream/lib/internal/streams/utils.js");

export function styleText(format: string | string[], text: string, options?: StyleOptions) {
  const validateStream = options?.validateStream ?? true;
  if (!validateStream && typeof format === "string" && typeof text === "string") {
    if (format === "none") return text;
    const style = Object.hasOwn(colors, format) ? colors[format] : undefined;
    if (style !== undefined) {
      const open = "\x1b[" + style[0] + "m";
      const close = "\x1b[" + style[1] + "m";
      return open + replaceClose(text, open, close, style[2]) + close;
    }
    if (format[0] === "#" && hexPattern.test(format)) {
      const open = hexOpen(format);
      return open + replaceClose(text, open, hexClose) + hexClose;
    }
  }
  if (typeof text !== "string") invalidType("text", text);
  if (options !== undefined && (options === null || typeof options !== "object" || Array.isArray(options))) optionError(options);
  if (typeof validateStream !== "boolean") booleanError(validateStream);
  let skipColorize = false;
  if (validateStream) {
    const stream = (options?.stream ?? process.stdout) as {isTTY?: unknown};
    // The Web bootstrap has no stdout. Keep the default output plain there.
    if (stream === undefined) skipColorize = true;
    else {
      if (!isReadableStream(stream) && !isWritableStream(stream) && !isNodeStream(stream)) streamError(stream);
      skipColorize = !shouldColorize(stream);
    }
  }
  const formats = Array.isArray(format) ? format : [format];
  let openCodes = "";
  let closeCodes = "";
  let processed = text;
  for (const key of formats) {
    if (key === "none") continue;
    if (typeof key === "string" && key[0] === "#") {
      if (!hexPattern.test(key)) invalidHex(key);
      if (skipColorize) continue;
      const open = hexOpen(key);
      openCodes += open;
      closeCodes = hexClose + closeCodes;
      processed = replaceClose(processed, open, hexClose);
      continue;
    }
    const style = typeof key === "string" && Object.hasOwn(colors, key) ? colors[key] : undefined;
    if (!style) invalidStyle(key);
    const open = "\x1b[" + style[0] + "m";
    const close = "\x1b[" + style[1] + "m";
    openCodes += open;
    closeCodes = close + closeCodes;
    processed = replaceClose(processed, open, close, style[2]);
  }
  if (skipColorize) return text;
  return openCodes + processed + closeCodes;
}
