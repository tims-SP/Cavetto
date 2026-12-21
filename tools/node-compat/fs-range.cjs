// Spec: docs/specs/node-compat.md
'use strict';

const { invalidType } = require('./module-errors.ts');

const kIoMaxLength = 2 ** 31 - 1;

function out(name, suffix, received) {
  return Object.assign(
    new RangeError(`The value of "${name}" is out of range. ${suffix} Received ${received}`),
    { code: 'ERR_OUT_OF_RANGE' }
  );
}

function validateOffsetLengthRead(offset, length, byteLength) {
  if (offset < 0) {
    throw out('offset', 'It must be >= 0.', offset);
  }
  if (length < 0) {
    throw out('length', 'It must be >= 0.', length);
  }
  if (length > byteLength - offset) {
    throw out('length', `It must be <= ${byteLength - offset}.`, length);
  }
}

function validateOffsetLengthWrite(offset, length, byteLength) {
  if (offset > byteLength) {
    throw out('offset', `It must be <= ${byteLength}.`, offset);
  }
  if (length > byteLength - offset) {
    throw out('length', `It must be <= ${byteLength - offset}.`, length);
  }
  if (typeof length !== 'number') {
    throw invalidType('length', 'number', length);
  }
  if (!Number.isInteger(length)) {
    throw out('length', 'It must be an integer.', length);
  }
  if (length < 0) throw out('length', 'It must be >= 0.', length);
  if (length > kIoMaxLength) {
    throw out('length', 'It must be >= 0 && <= 2147483647.', length);
  }
}

module.exports = { validateOffsetLengthRead, validateOffsetLengthWrite };
