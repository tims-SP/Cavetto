// Spec: docs/specs/scene-and-host.md, docs/specs/runtime-and-core.md, docs/specs/capability-and-platform.md (CON-SOLID-RENDERER, CTR-HOST-CONTRACT-0.1, CTR-SPIDERMONKEY-RUNTIME)
import type { Element } from "solid-js";
import { flush as flushSolid, render } from "../../../renderers/solid.js";
import { flush, getRoot, resetScene } from "../../../shared/scene.js";

export { clipboard } from "./clipboard.ts";
export type { ClipboardResult } from "./clipboard.ts";
export { notifications } from "./notifications.ts";
export type { NotificationResult } from "./notifications.ts";
export { picker } from "./picker.ts";
export type { PickTextFailure, PickTextResult } from "./picker.ts";
export { storage } from "./storage.ts";
export type { JsonValue, StorageResult } from "./storage.ts";
export { onAdmissionAvailable, readAdmissionResult } from "./admission-result.ts";
export type { AdmissionCheckpoint, AdmissionResult, AdmissionResultRead, AdmissionSubscription } from "./admission-result.ts";

/**
 * Mount the root Solid component once per application generation.
 *
 * @param view - Component rendered into the current application's Scene.
 * @throws If the generation already has a root or rendering fails.
 */
export function mount(view: () => Element): void {
  if (getRoot() !== null) {
    throw new Error("An application can mount only once per generation");
  }
  // The host runs this checkpoint after each turn, including Promise jobs.
  Object.assign(globalThis, {
    __cavettoTick(): void {
      flushSolid();
      flush();
    },
  });
  render(view, resetScene());
  flush();
}
