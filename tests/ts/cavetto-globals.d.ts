// 由 Host/测试替身注入的全局钩子（与 tools/run-ts.mjs、tests/ts 运行时契约对应）。
declare global {
  var __cavettoReplayMode: boolean | undefined;
  var __cavettoInstallHostOverride: ((override: unknown) => void) | undefined;
  var __cavettoRemoveHostOverride: ((overrideId: string) => void) | undefined;
}

export {};
