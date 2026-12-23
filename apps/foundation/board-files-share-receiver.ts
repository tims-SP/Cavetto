/** A Files text export enters Board only through a trusted Host transaction. */
interface Installation {
  readonly id: string;
  readonly generationId: string;
}

interface SelectedFile {
  readonly resourceRef: string;
  readonly objectVersion: string;
}

export interface FilesTextShareOffer {
  readonly requestId: string;
  readonly approvalId: string;
  readonly source: SelectedFile;
  readonly sender: Installation;
  readonly board: Installation;
}

interface ShareApproval extends FilesTextShareOffer {
  readonly purpose: "share-text" | "preview";
  readonly active: boolean;
}

export interface FilesTextShareReceipt {
  readonly requestId: string;
  readonly source: SelectedFile;
}

export interface ReceivedFilesTextSnapshot extends FilesTextShareReceipt {
  readonly text: string;
}

type Rejection = "cancelled" | "not-authorized" | "stale-installation" | "stale-selection" | "already-received";

export type FilesTextShareResult =
  | { readonly status: "received"; readonly receipt: FilesTextShareReceipt }
  | { readonly status: "rejected"; readonly reason: Rejection };

export interface FilesTextShareTransaction {
  readonly cancelled: boolean;
  readonly approval: ShareApproval | undefined;
  readonly sender: Installation | undefined;
  readonly board: Installation | undefined;
  readonly selectedFile: SelectedFile | undefined;
  readonly confirmedSnapshot: { readonly source: SelectedFile; readonly text: string } | undefined;

  /** Consume the approval and insert into the receiver store atomically. Never overwrite an existing snapshot. */
  commit(snapshot: ReceivedFilesTextSnapshot): "stored" | "already-received";
}

export interface FilesTextShareAuthority {
  /**
   * Read live Host state and run the callback synchronously in the same transaction as commit.
   * Serialize against selection/lifecycle changes, revocation, and cancellation. Use the
   * original request to resolve the fixed Board recipient, never a caller-selected fallback.
   */
  withShareTransaction(
    requestId: string,
    receive: (transaction: FilesTextShareTransaction) => FilesTextShareResult,
  ): FilesTextShareResult;
}

function sameInstallation(current: Installation | undefined, expected: Installation): boolean {
  return current !== undefined && current.id.length > 0 && current.generationId.length > 0 &&
    current.id === expected.id && current.generationId === expected.generationId;
}

function sameFile(current: SelectedFile | undefined, expected: SelectedFile): boolean {
  return current !== undefined && current.resourceRef.length > 0 && current.objectVersion.length > 0 &&
    current.resourceRef === expected.resourceRef &&
    current.objectVersion === expected.objectVersion;
}

export function receiveFilesTextSnapshot(
  offer: FilesTextShareOffer,
  authority: FilesTextShareAuthority,
): FilesTextShareResult {
  if (!offer.requestId || !offer.approvalId) return { status: "rejected", reason: "not-authorized" };

  return authority.withShareTransaction(offer.requestId, (transaction) => {
    if (transaction.cancelled) return { status: "rejected", reason: "cancelled" };

    const { approval, confirmedSnapshot } = transaction;
    if (approval === undefined || !approval.active || approval.purpose !== "share-text" ||
        approval.requestId !== offer.requestId || approval.approvalId !== offer.approvalId) {
      return { status: "rejected", reason: "not-authorized" };
    }
    if (!sameInstallation(transaction.sender, offer.sender) || !sameInstallation(approval.sender, offer.sender) ||
        !sameInstallation(transaction.board, offer.board) || !sameInstallation(approval.board, offer.board)) {
      return { status: "rejected", reason: "stale-installation" };
    }
    if (!sameFile(transaction.selectedFile, offer.source) || !sameFile(approval.source, offer.source) ||
        confirmedSnapshot === undefined || typeof confirmedSnapshot.text !== "string" ||
        !sameFile(confirmedSnapshot.source, offer.source)) {
      return { status: "rejected", reason: "stale-selection" };
    }

    const { resourceRef, objectVersion } = confirmedSnapshot.source;
    const receipt: FilesTextShareReceipt = { requestId: approval.requestId, source: { resourceRef, objectVersion } };
    const snapshot: ReceivedFilesTextSnapshot = {
      requestId: receipt.requestId,
      source: { ...receipt.source },
      text: confirmedSnapshot.text,
    };
    if (transaction.commit(snapshot) === "already-received") {
      return { status: "rejected", reason: "already-received" };
    }
    return { status: "received", receipt };
  });
}
