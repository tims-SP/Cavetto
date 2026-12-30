// Spec: docs/specs/node-compat.md
// Install on the same object used by util, sys and the assertion provider.
// The ordinary Worker already has its own timers and performance timeline.
const util = require("util");
const formatting = require("./util-format.ts");
const {transferableAbortController,transferableAbortSignal} = require("./signal-transfer.ts");
Object.assign(util, {
  transferableAbortController,transferableAbortSignal,
  aborted: require("./abort.ts").aborted,
  ...require("./util-diff.ts"),
  inspect: formatting.inspectValue,
  format: formatting.format,
  formatWithOptions: formatting.formatWithOptions,
});
Object.assign(util, {
  TextEncoder, TextDecoder, debug:util.debuglog,
  ...require("./util-functions.ts"),
  ...require("./util-text.ts"),
  ...require("./rate-limit.ts"),
  ...require("./mime.cjs"),
  ...require("./parse-env.ts"),
  ...require("./parse-args.cjs"),
});
const {os,systemErrors} = require("./linux-constants.json");
Object.assign(util,require("./system-errors.ts").systemErrors(systemErrors,os.signals));
