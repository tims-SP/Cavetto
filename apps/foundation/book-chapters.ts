// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
interface CurrentPassage {
  position: number;
  passages: number;
  chapterWindow?: unknown;
}

/** Bad or absent chapter metadata must leave ordinary page turns available. */
export function chapterTargets(current: CurrentPassage | null | undefined) {
  if (!current) return;
  const { position, passages, chapterWindow: offsets } = current;
  if (!offsets || typeof offsets !== "object" || !("previous" in offsets) ||
      !("start" in offsets) || !("next" in offsets)) return;
  const { previous, start, next } = offsets;
  const valid = (value: unknown): value is number => typeof value === "number" &&
    Number.isSafeInteger(value) && value >= 0 && value < passages;
  if (!Number.isSafeInteger(passages) || !valid(position) || !valid(start) || start > position ||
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
