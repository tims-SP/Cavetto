// Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
export const readerResourceReviewDeclaration = Object.freeze({ version: 1 as const });

export type ResourceReviewSource = {
  sourceId: string;
  url: string;
} & (
  | { phase: "idle" | "reviewing" | "declined" }
  | { phase: "refreshing"; requestId: string }
);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isSource(value: unknown): value is ResourceReviewSource {
  if (!isRecord(value) || typeof value.sourceId !== "string" || !value.sourceId
    || typeof value.url !== "string" || !value.url) return false;
  if (value.phase === "refreshing") {
    return Object.keys(value).length === 4 && typeof value.requestId === "string" && value.requestId.length > 0;
  }
  return Object.keys(value).length === 3
    && (value.phase === "idle" || value.phase === "reviewing" || value.phase === "declined");
}

// Only the Host can acknowledge the declaration for this installation.
export function readResourceReview(
  value: unknown,
  declaration: typeof readerResourceReviewDeclaration | undefined,
): ReadonlyMap<string, ResourceReviewSource> | undefined {
  if (!declaration || !isRecord(value) || Object.keys(value).length !== 2
    || value.version !== declaration.version || !Array.isArray(value.sources)) return;
  const sources = new Map<string, ResourceReviewSource>();
  for (const row of value.sources) {
    if (!isSource(row) || sources.has(row.sourceId)) return;
    sources.set(row.sourceId, row);
  }
  return sources;
}
