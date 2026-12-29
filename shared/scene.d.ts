/** 类型声明：shared/scene.js 为必要保留的 JS 运行时，见 docs/TYPESCRIPT_STYLE.md §1。 */
export interface SceneNode {
  id: number;
  type: string;
  name: string;
  data: string;
  attrs: Record<string, unknown> | null;
  parent: SceneNode | null;
  children: SceneNode[];
  _first: SceneNode | null;
  _last: SceneNode | null;
  _prev: SceneNode | null;
  _next: SceneNode | null;
  _virtual: boolean;
  [key: string]: unknown;
}

export type SceneNodeRef = SceneNode | number | null | undefined;
export type SceneOptions = Record<string, unknown>;

export function currentGeneration(): number;
export function nextGeneration(): number;
export function makeNode(type: string, name?: string, data?: unknown): SceneNode;
export function resetScene(): SceneNode;
export function getRoot(): SceneNode | null;
export function findByNumericId(id: number): SceneNode | null;
export function flush(): unknown[];
export function toMotionValue(value: unknown): Record<string, unknown>;
export function registerMotionIdentity(node: SceneNodeRef, opts?: SceneOptions): void;
export function emitMotion(node: SceneNodeRef, opts?: SceneOptions): void;
export function registerMotionGroup(opts?: SceneOptions): void;
export function emitSharedTransition(opts?: SceneOptions): void;
export function registerSharedElement(node: SceneNodeRef, opts?: SceneOptions): void;
export function evictMotionElement(node: SceneNodeRef, elementId: string, reason?: string): void;
export function updateMotionEnvironment(opts?: SceneOptions): void;
export function attach(parent: SceneNode, node: SceneNode, before?: SceneNode | null): void;
export function detach(node: SceneNode): void;
export function changeText(node: SceneNode, value: unknown): void;
export function setAttr(node: SceneNode, key: string, value: unknown): void;
export function removeAttr(node: SceneNode, key: string): void;
export function setListener(node: SceneNode, type: string, handler: unknown, enabled?: boolean): void;
export function swapListener(node: SceneNode, type: string, prevHandler: unknown, nextHandler: unknown): void;
export function findById(node: SceneNode | null, id: string): SceneNode | null;
/** Check the original public ID and mounted event path after a synchronous UI update. */
export function isCurrentEvent(event: unknown): boolean;
export function dispatchHostEvent(payload: Record<string, unknown> | readonly Record<string, unknown>[]): boolean;
export function dispatchEvent(id: string, type?: string): unknown;
export function getText(node: SceneNode): string;
export function snapshot(node?: SceneNode | null): unknown;
export function assertScene(count: number, start: number, theme: string): unknown;
export function assertEventClicks(count: number): void;
export function assertReorder(): void;
export function registerHmrBoundary(moduleId: string, opts?: SceneOptions): unknown;
export function registerDebugProvider(providerId: string, handlers: SceneOptions): unknown;
export function registerDebugStore(storeId: string, handlers: SceneOptions): unknown;
export function getActiveHostOverride(portOrFixtureId: string): SceneOptions | null;
/** Debug-only controlled Host result, or null without an active override.
 * The Host validates the bound subject, generation, scope and dependency port.
 * Rejects on cancellation, unavailable bridge or failed dependency execution.
 */
export function consumeHostOverride(port: string, signal?: AbortSignal): Promise<unknown>;
