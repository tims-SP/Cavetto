/** Executes a zero-argument callback during the trusted application build and inlines its data result. */
declare function comptime<T>(callback: () => T): Awaited<T>;
