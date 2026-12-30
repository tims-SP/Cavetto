// Spec: docs/specs/node-compat.md
import {stripVTControlCharacters} from "./util-text.ts";

const emoji = /^\p{Emoji_Presentation}$/u;
const zeroWidth = /^[\p{Cc}\p{Cf}\p{Me}\p{Mn}]$/u;

function charWidth(codePoint: number, char: string): number {
  // Node 24 counts each emoji-presentation code point independently, even
  // adjacent regional indicators. A soft hyphen is the visible Cf exception.
  if (codePoint !== 0xAD && zeroWidth.test(char)) return 0;
  if (emoji.test(char)) return 2;
  if (codePoint >= 0x1100 && codePoint <= 0x115F) return 2;
  if (codePoint === 0x2329 || codePoint === 0x232A) return 2;
  if (codePoint >= 0x2E80 && codePoint <= 0xA4CF) return 2;
  if (codePoint >= 0xAC00 && codePoint <= 0xD7A3) return 2;
  if (codePoint >= 0xF900 && codePoint <= 0xFAFF) return 2;
  if (codePoint >= 0xFE10 && codePoint <= 0xFE19) return 2;
  if (codePoint >= 0xFE30 && codePoint <= 0xFE6F) return 2;
  if (codePoint >= 0xFF00 && codePoint <= 0xFF60) return 2;
  if (codePoint >= 0xFFE0 && codePoint <= 0xFFE6) return 2;
  if (codePoint >= 0x1F200 && codePoint <= 0x1F202) return 2;
  if (codePoint >= 0x1F210 && codePoint <= 0x1F23B) return 2;
  if (codePoint >= 0x1F240 && codePoint <= 0x1F248) return 2;
  if (codePoint >= 0x1F250 && codePoint <= 0x1F251) return 2;
  if (codePoint >= 0x1F260 && codePoint <= 0x1F265) return 2;
  if (codePoint >= 0x1F300 && codePoint <= 0x1FAFF) return 2;
  if (codePoint >= 0x20000 && codePoint <= 0x3FFFD) return 2;
  return 1;
}

export function columns(text: string) {
  let width = 0;
  for (const char of stripVTControlCharacters(text).normalize("NFC")) {
    width += charWidth(char.codePointAt(0)!, char);
  }
  return width;
}

export function displayPosition(text: string, width: number, tabSize: number) {
  const limit = width > 0 ? width : Infinity;
  let rows = 0, offset = 0;
  for (const char of stripVTControlCharacters(text)) {
    if (char === "\n") {
      rows += Math.ceil(offset / limit) || 1;
      offset = 0;
      continue;
    }
    if (char === "\t") {
      offset += tabSize - offset % tabSize;
      continue;
    }
    const cells = charWidth(char.codePointAt(0)!, char);
    if (cells === 2 && (offset + 1) % limit === 0) offset++;
    offset += cells;
  }
  return {cols: offset % limit, rows: rows + Math.floor(offset / limit)};
}
