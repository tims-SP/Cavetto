// Spec: docs/specs/node-compat.md
import {stripVTControlCharacters} from "./util-text.ts";

const emoji = /^(?:\p{Emoji_Modifier_Base}|\p{Emoji_Modifier}|\p{Emoji_Presentation}|[\u{1F1E6}-\u{1F1FF}])$/u;
const variationSelector = /^\u{FE0F}$/u;
const regionalIndicator = /^[\u{1F1E6}-\u{1F1FF}]$/u;
const control = /^\p{Cc}$/u;
const format = /^\p{Cf}$/u;
const mark = /^\p{M}$/u;

function charWidth(codePoint: number, char: string, previous: number): number {
  if (control.test(char) || format.test(char) || mark.test(char)) return 0;
  if (variationSelector.test(char)) return 0;
  if (codePoint === 0x200D) return 0;
  if (regionalIndicator.test(char)) {
    return previous === 0 ? 1 : 0;
  }
  if (emoji.test(char)) return 2;
  if (codePoint >= 0x1100 && codePoint <= 0x115F) return 2;
  if (codePoint >= 0x2E80 && codePoint <= 0xA4CF) return 2;
  if (codePoint >= 0xAC00 && codePoint <= 0xD7A3) return 2;
  if (codePoint >= 0xF900 && codePoint <= 0xFAFF) return 2;
  if (codePoint >= 0xFE30 && codePoint <= 0xFE6F) return 2;
  if (codePoint >= 0xFF00 && codePoint <= 0xFF60) return 2;
  if (codePoint >= 0xFFE0 && codePoint <= 0xFFE6) return 2;
  if (codePoint >= 0x1F300 && codePoint <= 0x1FAFF) return 2;
  if (codePoint >= 0x20000 && codePoint <= 0x3FFFD) return 2;
  return 1;
}

export function columns(text: string) {
  return displayPosition(text, Infinity, 8).cols;
}

export function displayPosition(text: string, width: number, tabSize: number) {
  const limit = width > 0 ? width : Infinity;
  let cols = 0, rows = 0, previous = 0;
  for (const char of stripVTControlCharacters(text)) {
    if (char === "\n" || char === "\r") {
      if (char === "\n") rows++;
      cols = previous = 0;
      continue;
    }
    const cells = char === "\t" ? tabSize - cols % tabSize : charWidth(char.codePointAt(0)!, char, previous);
    if (cells === 2 && cols + cells > limit) { rows++; cols = 0; }
    cols += cells;
    if (cols >= limit) { rows += Math.floor(cols / limit); cols %= limit; }
    previous = cells;
  }
  return {cols, rows};
}
