export {};

declare const compileTimeTag: unique symbol;
type ReadonlyData<T> = T extends object ? { readonly [K in keyof T]: ReadonlyData<T[K]> } : T;

declare global {
  /** Describes build-produced data, without adding a runtime property. The compiler validates provenance independently. */
  type CompileTime<T> = T extends null | undefined ? T : ReadonlyData<T> & {
    readonly [compileTimeTag]: true;
  };

  /** Executes a zero-argument callback during the trusted application build and inlines its data result. */
  function comptime<T>(callback: () => T): CompileTime<Awaited<T>>;
}
