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
  let bytes = 0;
  for (const character of record.note) {
    const point = character.codePointAt(0) ?? 0;
    bytes += point < 128 ? 1 : point < 2048 ? 2 : point < 65536 ? 3 : 4;
    if (bytes > 4096) return;
  }
  return {highlight:record.highlight, note:record.note};
}

export function passageAnnotationValue(value: PassageAnnotation): PassageAnnotation | null {
  if (!readPassageAnnotation(value)) throw Error("Use at most 4096 UTF-8 bytes for this note.");
  return value.highlight || value.note ? value : null;
}
