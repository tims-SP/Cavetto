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
  // book_export_excerpt sends a decimal string. Convert only this wire
  // field before checking the same immutable snapshot used by Board.
  if (!value || typeof value !== "object" || Array.isArray(value) ||
      !("passage" in value) || !Object.hasOwn(value, "passage")) return null;
  const raw = value.passage;
  if (typeof raw !== "string" || !/^[1-9][0-9]{0,15}$/.test(raw)) return null;
  try {
    const {title, chapter, passage, revision, text} = sourceExcerpt({...value, passage: Number(raw)});
    return text + "\n\n— " + title + " · " + chapter + " · passage " + passage + " · SHA-256 " + revision + "\n";
  } catch {
    return null;
  }
}
