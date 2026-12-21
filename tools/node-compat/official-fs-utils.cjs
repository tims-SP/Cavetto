// Spec: docs/specs/node-compat.md
// Exposed only by the official runner with --expose-internals.
const {BigIntStats}=require('./official-bindings.cjs').internalBinding('fs');
const {validateRmdirOptions}=require('./fs-rmdir.cjs');
module.exports={BigIntStats,validateRmdirOptions};
Object.assign(module.exports,require('./fs-range.cjs'));
