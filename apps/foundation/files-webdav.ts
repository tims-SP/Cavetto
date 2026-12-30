// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Files decides how an article can be created and checked. No directory,
// credentials, body, authorization or I/O crosses this planning boundary.
export const MAX_ARTICLE_BYTES = 256 * 1024;

interface ArticleVersion {
  readonly sha256: string;
  readonly bytes: number;
}

type ArticlePlan = {
  readonly version: 1;
  readonly name: string;
  readonly timeoutMs: number;
} & ({
  readonly method: "PUT";
  readonly contentType: "text/plain;charset=UTF-8";
  readonly ifNoneMatch: "*";
  readonly successStatus: 201;
  readonly conflictStatuses: readonly [409, 412];
} | {
  readonly method: "GET";
  readonly successStatus: 200;
});

function articleVersion(value: unknown): value is ArticleVersion {
  return typeof value === "object" && value !== null && !Array.isArray(value) &&
    Object.hasOwn(value, "sha256") && "sha256" in value &&
    typeof value.sha256 === "string" && /^[a-f0-9]{64}$/.test(value.sha256) &&
    Object.hasOwn(value, "bytes") && "bytes" in value && typeof value.bytes === "number" &&
    Number.isSafeInteger(value.bytes) && value.bytes >= 1 && value.bytes <= MAX_ARTICLE_BYTES;
}

/** Return null for an invalid or extended request. This plan confers no authority. */
export function filesWebDAVPlan(request: unknown): ArticlePlan | null {
  if (!articleVersion(request) || Object.keys(request).length !== 3 ||
      !Object.hasOwn(request, "purpose") || !("purpose" in request)) return null;
  const name = `article-${request.sha256.slice(0, 16)}.txt`;
  const common = { version: 1, name, timeoutMs: 30_000 } as const;
  switch (request.purpose) {
    case "create":
      return { ...common, method: "PUT", contentType: "text/plain;charset=UTF-8", ifNoneMatch: "*",
        successStatus: 201, conflictStatuses: [409, 412] };
    case "readback":
    case "verify":
      return { ...common, method: "GET", successStatus: 200 };
    default:
      return null;
  }
}
