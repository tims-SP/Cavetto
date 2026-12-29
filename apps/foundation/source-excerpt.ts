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
