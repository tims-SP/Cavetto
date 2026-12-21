import { snapshotData } from "./constant-data.mjs";

type MacroResult<T> = T extends PromiseLike<unknown>
  ? Promise<CompileTime<Awaited<T>>>
  : CompileTime<T>;

/** Marks a trusted build-only function's result while preserving its parameter signature. */
export function defineMacro<A extends unknown[], R>(
  fn: (...args: A) => R,
): (...args: A) => MacroResult<R> {
  return fn as (...args: A) => MacroResult<R>;
}

/** In a .macro.ts module, explicitly declare a build-only immutable data snapshot. */
export function defineConstant<T>(value: T): CompileTime<T> {
  return snapshotData(value) as CompileTime<T>;
}
