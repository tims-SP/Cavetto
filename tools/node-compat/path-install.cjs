// Spec: docs/specs/node-compat.md
const path = require("path");
require("./path-compat.ts").installPathCompat(path);
const {matchesGlob}=require("./path-glob.ts");
path.posix.matchesGlob=matchesGlob(false);
path.win32.matchesGlob=matchesGlob(true);
path.matchesGlob=path.posix.matchesGlob;
module.exports = path;
