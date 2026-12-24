// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
interface CurrentPassage {
  position: number;
  passages: number;
  chapterWindow?: unknown;
  chapterStarts?: unknown;
}

function fromStarts(input: unknown, position: number, passages: number) {
  if (!Array.isArray(input) || input.length < 2 || input.length > 4096 || input[0] !== 0) return;
  let index = -1;
  for (let i = 0; i < input.length; i++) {
    const offset: unknown = input[i];
    if (typeof offset !== "number" || !Number.isSafeInteger(offset) || offset < 0 ||
        offset >= passages || (i > 0 && offset <= input[i - 1])) return;
    if (offset <= position) index = i;
  }
  if (index < 0) return;
  return {previous:input[index - 1] ?? null, start:input[index], next:input[index + 1] ?? null};
}

/** Bad or absent chapter metadata must leave ordinary page turns available. */
export function chapterTargets(current: CurrentPassage | null | undefined) {
  if (!current) return;
  const { position, passages, chapterStarts } = current;
  if (!Number.isSafeInteger(passages) || !Number.isSafeInteger(position) || position < 0 || position >= passages) return;
  const offsets = chapterStarts === undefined ? current.chapterWindow : fromStarts(chapterStarts, position, passages);
  if (!offsets || typeof offsets !== "object" || !("previous" in offsets) ||
      !("start" in offsets) || !("next" in offsets)) return;
  const { previous, start, next } = offsets;
  const valid = (value: unknown): value is number => typeof value === "number" &&
    Number.isSafeInteger(value) && value >= 0 && value < passages;
  if (!valid(start) || start > position ||
      (previous === null && start !== 0) ||
      (previous !== null && (!valid(previous) || previous >= start)) ||
      (next !== null && (!valid(next) || next <= position)) ||
      (previous === null && next === null)) return;
  return {
    previous: previous ?? undefined,
    start: start < position ? start : undefined,
    next: next ?? undefined,
  };
}
