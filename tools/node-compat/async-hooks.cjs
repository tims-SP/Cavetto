// The Node API must not expose the internal Map snapshots or scheduler
// operations. Host resources import async-context.cjs privately.
const {AsyncLocalStorage,AsyncResource,createHook}=require('./async-context.cjs');
module.exports={AsyncLocalStorage,AsyncResource,createHook};
