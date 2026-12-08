// @ts-check
/** @type {import('@stryker-mutator/api/core').PartialStrykerOptions} */
const config = {
  packageManager: "npm",
  reporters: ["clear-text", "json"],
  jsonReporter: {
    fileName: "target/stryker-mutation-report.json",
  },
  disableTypeChecks: false,
  ignorePatterns: [
    "target",
    "target/**",
    "dist",
    "dist/**",
    "crates",
    "crates/**",
    "platforms",
    "platforms/**",
    ".zed-source",
    ".zed-source/**",
    "docs",
    "docs/**",
    "linux",
    "linux/**",
    "results",
    "results/**",
  ],
  testRunner: "command",
  commandRunner: {
    command: "node tools/run-ts.mjs tests/ts/run-redux-property-tests.ts",
  },
  mutate: [
    "packages/cavetto-devtools-redux/index.js",
    "apps/settings-redux/store.js",
  ],
  coverageAnalysis: "off",
  concurrency: 2,
  timeoutMS: 15000,
  thresholds: {
    high: 75,
    low: 55,
    break: null,
  },
};

export default config;
