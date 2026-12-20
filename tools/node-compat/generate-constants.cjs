// Spec: docs/specs/node-compat.md. The virtual filesystem, signal and errno ABI
// uses the pinned Linux Node numbers, including when built on another platform.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
if (process.platform !== 'linux' || process.arch !== 'x64' || process.versions.node !== '24.24.0') {
  throw Error('Generate the compatibility tables with Linux x64 Node.js 24.24.0');
}
const zlib = require('node:zlib');
const numbers = object => Object.fromEntries(Object.getOwnPropertyNames(object).sort()
  .filter(name => typeof object[name] === 'number').map(name => [name, object[name]]));
const os = require('node:os').constants;
const constants = require('node:constants');
const included = {...fs.constants, ...os.errno, ...os.signals, ...os.dlopen, ...os.priority};
const extra = Object.fromEntries(Object.entries(numbers(constants)).filter(([k]) => !(k in included)));
// Node counts aliases more than once in size and forEach, but not values().
const allowedNodeEnvironmentFlags = [];
process.allowedNodeEnvironmentFlags.forEach(flag => allowedNodeEnvironmentFlags.push(flag));
const spec = {
  asyncWrapProviders: {...require("node:async_hooks").asyncWrapProviders},
  allowedNodeEnvironmentFlags,
  http2: {...require("node:http2").constants},
  sqlite: numbers(require("node:sqlite").constants),
  fs: numbers(fs.constants), os, extra,
  performance: {...require("node:perf_hooks").constants},
  systemErrors: [...require('node:util').getSystemErrorMap()],
  zlib: Object.fromEntries(Object.entries(numbers(zlib.constants)).filter(([,v]) => Number.isFinite(v))),
  zlibExports: Object.keys(numbers(zlib)).filter(k => k in zlib.constants),
};
const dest = path.join(__dirname, 'linux-constants.json');
const source = JSON.stringify(spec, null, 2) + '\n';
if (process.argv.includes('--check')) {
  if (fs.readFileSync(dest, 'utf8') !== source) throw Error('Stale Linux ABI constants');
} else fs.writeFileSync(dest, source);

// Public MODP parameters (RFC 2409 and RFC 3526), shared by all Rust targets.
const groups = [1, 2, 5, 14, 15, 16, 17, 18].map(id => {
  const name = 'modp' + id;
  const dh = require('node:crypto').getDiffieHellman(name);
  if (dh.getGenerator('hex') !== '02') throw Error('Unexpected MODP generator');
  return name + ' ' + dh.getPrime('hex') + '\n';
}).join('');
const modp = path.join(__dirname, '../../crates/cavetto-spidermonkey/src/node_crypto/modp.txt');
if (process.argv.includes('--check')) {
  if (fs.readFileSync(modp, 'utf8') !== groups) throw Error('Stale MODP parameters');
} else fs.writeFileSync(modp, groups);
