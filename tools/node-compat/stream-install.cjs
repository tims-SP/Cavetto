// Spec: docs/specs/node-compat.md
// All realm-local adapters must patch the same stream and promises exports.
const stream = require("stream");
const adapters = require("./stream-adapters.ts");
adapters.installAdapters();
require("./stream-dispose.ts").installStreamDisposal();
const streamState = require("readable-stream/lib/internal/streams/state.js");
const streamUtils = require("readable-stream/lib/internal/streams/utils.js");
streamState.setDefaultHighWaterMark(false,65536);
Object.assign(stream,{
  getDefaultHighWaterMark:streamState.getDefaultHighWaterMark,
  setDefaultHighWaterMark:streamState.setDefaultHighWaterMark,
  isDestroyed:streamUtils.isDestroyed, isWritable:streamUtils.isWritable,
  duplexPair:adapters.duplexPair,
});
const streamPromises = require("./stream-promises.cjs");
module.exports = {stream,streamPromises};
