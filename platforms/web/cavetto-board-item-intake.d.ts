// The static Web loader serves the adjacent JS directly. Keep the trusted
// sender bindings checked against the two application sender contracts.
import type {createImageItemSender} from "../../apps/foundation/image-item-sender.ts";
import type {HistoryHandoff, HistoryTextSnapshot} from "../../apps/foundation/history-item-sender.ts";

type ImageHost = Parameters<typeof createImageItemSender>[0];
type ImageOffer = Parameters<ImageHost["confirm"]>[0];
type HistoryContext = NonNullable<ReturnType<HistoryHandoff["current"]>>;
type SnapshotKind = "image-item" | "history-text";

interface HistoryMetadata {
  readonly timestamp: number;
  readonly owner: string;
  readonly status: string;
}

export interface BoardHistorySnapshot extends HistoryTextSnapshot, HistoryMetadata {
  readonly snapshotId: string;
}

export interface BoardImageSource {
  readonly lifetime: AbortSignal;
  readonly gesture: () => boolean;
  /** Metadata only. Advance selectionGeneration on every selection action. */
  current(): Pick<ImageOffer, "selectionId" | "selectionGeneration" | "version" | "authorizationGeneration"> | undefined;
  /** Capture the pinned, authorized object after consent. */
  capture(offer: ImageOffer, signal: AbortSignal): Promise<{readonly version:string; readonly image:Blob} | undefined>;
}

export interface BoardHistorySource {
  readonly lifetime: AbortSignal;
  readonly gesture: () => boolean;
  /** selectionId changes on every selection. Metadata belongs to that version. */
  current(): Omit<HistoryContext, "recipient" | "selected"> & {
    readonly selected: HistoryContext["selected"] & HistoryMetadata;
  } | undefined;
}

export interface BoardItemIntake {
  bindImage(source: BoardImageSource): ImageHost;
  bindHistory(source: BoardHistorySource): HistoryHandoff;
}

interface BoardItemIntakeOptions {
  readonly store: {
    append(kind: SnapshotKind, id: string, data: Blob, live: () => boolean, claim: () => boolean): Promise<boolean>;
  };
  recipient(): {
    readonly image: ImageOffer["recipient"];
    readonly history: HistoryContext["recipient"];
  } | undefined;
  confirm(kind: SnapshotKind, signal: AbortSignal, gesture: () => boolean):
    Promise<{readonly signal:AbortSignal; finish():void} | undefined>;
}

export const BOARD_IMAGE_LIMIT: number;
export const BOARD_HISTORY_LIMIT: number;
export const BOARD_ITEM_COUNT: number;
export function boardSnapshotId(value: unknown): value is string;
export function validHistorySnapshot(snapshot: unknown): snapshot is BoardHistorySnapshot;
export function createBoardItemIntake(options: BoardItemIntakeOptions): BoardItemIntake;
