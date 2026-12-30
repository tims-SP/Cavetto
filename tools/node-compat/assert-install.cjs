// Spec: docs/specs/node-compat.md
// Mutate the realm's existing util and pinned assert exports exactly once.
const util = require("util");
const assert = require("./assert-ok.ts").installAssertOk();
util.isDeepStrictEqual = require("assert/build/internal/util/comparisons.js").isDeepStrictEqual;
Object.assign(util,require("./assertions.ts").installAssertions(util.isDeepStrictEqual));
module.exports = assert;
