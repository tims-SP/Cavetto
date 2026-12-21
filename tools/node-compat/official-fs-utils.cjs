// Spec: docs/specs/node-compat.md
// Exposed only by the official runner with --expose-internals.
const {BigIntStats,getDirent,getDirents}=require('./official-bindings.cjs').internalBinding('fs');
const {validateRmdirOptions}=require('./fs-rmdir.cjs');
module.exports={BigIntStats,getDirent,getDirents,validateRmdirOptions,...require('./fs-range.cjs')};
