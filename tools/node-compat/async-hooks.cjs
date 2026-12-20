// Do not expose native scope snapshots or scheduler operations.
const {
  AsyncLocalStorage, AsyncResource, createHook, executionAsyncId, executionAsyncResource, triggerAsyncId,
} = require("./async-context.cjs");
// The identifiers describe the pinned ABI. Only the runtime's actual
// resources emit events through createHook.
const asyncWrapProviders=Object.freeze(Object.assign(Object.create(null),
  require("./linux-constants.json").asyncWrapProviders));
module.exports = {
  asyncWrapProviders,
  AsyncLocalStorage, AsyncResource, createHook, executionAsyncId, executionAsyncResource, triggerAsyncId,
};
