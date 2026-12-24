// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import {sourceExcerpt} from "./board-document.ts";

/** A portable text copy retains the quotation and its exact parsed source
 * context. This is an application format, shared by hosts without a Rust
 * business formatter. It grants no access to the original publication.
 */
export function exportSourceExcerpt(value: unknown): string {
  const snapshot = sourceExcerpt(value);
  return snapshot.text + "\n\n— " + snapshot.title + " · " + snapshot.chapter + " · passage " + snapshot.passage +
    "\nSource revision: " + snapshot.revision + "\n";
}

// Direct Books Markdown has its own historical format. Hosts supply the
// saved snapshot and own the write, receipt and final-byte digest.
export function formatBookExport(value: unknown): string | null {
  const { title, chapter, passage, revision, text } = (value ?? {}) as Record<string, unknown>;
  if (typeof title !== "string" || typeof chapter !== "string" || typeof text !== "string" ||
      typeof revision !== "string" || typeof passage !== "string" || !/^(0|[1-9][0-9]*)$/.test(passage)) {
    return null;
  }
  return text + "\n\n— " + title + " · " + chapter + " · passage " + passage + " · SHA-256 " + revision + "\n";
}
