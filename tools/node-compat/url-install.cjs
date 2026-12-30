// Spec: docs/specs/node-compat.md
// This module is instantiated separately by each application and ordinary
// Worker. Only blobs registered in this realm can be resolved or revoked.
const {URL,URLSearchParams} = require("whatwg-url");
const crypto = require("./crypto.cjs");
const binary = require("./binary.ts");
const buffer = require("buffer");
const objectURLs = new Map();
URL.createObjectURL = blob => {
  if (!(blob instanceof binary.Blob)) throw Object.assign(new TypeError('Expected a Blob'),{code:'ERR_INVALID_ARG_TYPE'});
  const id = "blob:nodedata:" + crypto.randomUUID();
  objectURLs.set(id,blob);
  return id;
};
URL.revokeObjectURL = function(id) {
  if (!arguments.length) throw Object.assign(new TypeError('The "url" argument must be specified'),{code:"ERR_MISSING_ARGS"});
  objectURLs.delete(String(id));
};
buffer.resolveObjectURL = id => {
  const blob=objectURLs.get(id);
  return blob?.slice(0,blob.size,blob.type);
};

// The slash selects the pinned legacy provider, bypassing the public
// Worker alias while retaining its original querystring compatibility.
const legacy = require("url/");
require("./legacy-url.ts").installLegacyUrl(legacy,require("./querystring.cjs"));
module.exports = {...legacy,URL,URLSearchParams,URLPattern:require("./url-pattern.cjs"),...require("./url-helpers.ts")};
