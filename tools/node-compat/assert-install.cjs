// Spec: docs/specs/node-compat.md
// Mutate the realm's existing util and pinned assert exports exactly once.
const util = require("util");
// The pinned comparator captures util.types when first loaded.
const crypto = require("./crypto.cjs");
util.types=require("./util-types.ts").installTypes(util.types);
Object.assign(util.types,{
  isKeyObject:value=>value instanceof crypto.KeyObject,
  isCryptoKey:value=>value instanceof crypto.CryptoKey,
});
const assert = require("./assert-ok.ts").installAssertOk();
util.isDeepStrictEqual = require("assert/build/internal/util/comparisons.js").isDeepStrictEqual;
Object.assign(util,require("./assertions.ts").installAssertions(util.isDeepStrictEqual));
module.exports = assert;
