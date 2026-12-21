// SpiderMonkey does not require TextEncoder. Count Unicode scalars without allocating a buffer.
export function withinLimit(text: string, bytes: number): boolean {
  if (text.length > bytes || /[\uD800-\uDFFF]/u.test(text)) return false;
  let size = 0;
  for (const char of text) {
    const cp = char.codePointAt(0) ?? 0;
    size += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
    if (size > bytes) return false;
  }
  return true;
}
