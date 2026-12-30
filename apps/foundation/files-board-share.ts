// Spec: docs/product/features/FTR-ECO-003-article-save.md
import { SHARED_TEXT_BYTES, SHARED_TEXT_COUNT } from "./board-files-share-receiver.ts";

export type FilesBoardReceipt =
  | { status: "received"; ordinal: number }
  | { status: "invalid" | "duplicate" | "full" | "too-large" | "denied" | "failed" | "unavailable" };

/** Only a committed, numbered receipt can direct a user to an entry on Board. */
export function filesBoardMessage(receipt?: FilesBoardReceipt): string | undefined {
  if (!receipt) return;
  switch (receipt.status) {
    case "received":
      if (Number.isSafeInteger(receipt.ordinal) && receipt.ordinal > 0 && receipt.ordinal <= SHARED_TEXT_COUNT) {
        return `Shared with Board. Under “Text shared from Files”, choose “Open shared text ${receipt.ordinal}”.`;
      }
      break;
    case "full":
      return `Could not share this file. Board already holds ${SHARED_TEXT_COUNT} shared texts. The file is still in Files.`;
    case "too-large":
      return `Could not share this file. Board's shared texts would exceed ${SHARED_TEXT_BYTES >> 10} KiB. The file is still in Files.`;
    case "denied":
      return "File share cancelled.";
    case "unavailable":
      return "Could not confirm this selection. Open Board to review shared texts.";
  }
  return "Could not share this file. Check Board sharing and select it again.";
}
