/** The application owns passage annotations; hosts store bounded opaque JSON. */
export interface PassageAnnotation {
  highlight: boolean;
  note: string;
}

export function readPassageAnnotation(value: unknown): PassageAnnotation | undefined {
  if (value == null) return {highlight:false, note:""};
  if (typeof value !== "object" || Array.isArray(value)) return;
  const record = value as Record<string, unknown>;
  if (Object.keys(record).length !== 2 || typeof record.highlight !== "boolean" || typeof record.note !== "string") return;
  if (record.note.length > 4096) return;
  const bytes = utf8Bytes(record.note);
  if (bytes > 4096) return;
  return {highlight:record.highlight, note:record.note};
}

export function passageAnnotationValue(value: PassageAnnotation): PassageAnnotation | null {
  const annotation = readPassageAnnotation(value);
  if (!annotation) throw new RangeError("Use at most 4096 UTF-8 bytes for this note.");
  // Keep legacy notes readable as the expected value of a repair. Only
  // new text must round-trip through the hosts' UTF-8 storage.
  if (/[\uD800-\uDFFF]/u.test(annotation.note)) {
    throw new RangeError("Replace invalid characters in this note and try again.");
  }
  if (!annotation.highlight && !annotation.note) return null;
  // Both hosts bound the entire slot, including JSON escaping.
  if (utf8Bytes(JSON.stringify(annotation)) > 8192) {
    throw new RangeError("Shorten this note or use fewer quotes, backslashes or line breaks.");
  }
  return annotation;
}

function utf8Bytes(text: string): number {
  let bytes = 0;
  for (const character of text) {
    const point = character.codePointAt(0) ?? 0;
    bytes += point < 128 ? 1 : point < 2048 ? 2 : point < 65536 ? 3 : 4;
  }
  return bytes;
}
