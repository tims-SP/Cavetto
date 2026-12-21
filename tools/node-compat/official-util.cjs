// Spec: docs/specs/node-compat.md
'use strict';

const util = require('util');

const encodingsMap = {
  ascii: 'ascii',
  utf8: 'utf8',
  base64: 'base64',
  utf16le: 'utf16le',
  latin1: 'latin1',
  hex: 'hex',
  buffer: 'buffer',
  base64url: 'base64url',
};

const customInspectSymbol = util.inspect.custom;

function pendingDeprecate(fn, msg, code) {
  if (process.execArgv.includes('--pending-deprecation')) {
    return util.deprecate(fn, msg, code, {modifyPrototype:false});
  }
  function deprecated(...args) { return Reflect.apply(fn, this, args); }
  Object.defineProperty(deprecated, 'length', Object.getOwnPropertyDescriptor(fn, 'length'));
  return deprecated;
}

// These upstream probes deliberately block the standalone test thread to
// let deadlines expire. Atomics.wait is unavailable on the JS thread.
function sleep(delay) {
  if (typeof delay !== 'number' || !Number.isInteger(delay) || delay < 0 || delay > 0xffffffff) {
    throw Object.assign(new RangeError(`The "delay" argument must be an unsigned 32-bit integer. Received ${util.inspect(delay)}`),
      {code: 'ERR_OUT_OF_RANGE'});
  }
  const end = process.hrtime.bigint() + BigInt(delay) * 1000000n;
  while (process.hrtime.bigint() < end) {}
}

module.exports = {encodingsMap, customInspectSymbol, pendingDeprecate, sleep};
