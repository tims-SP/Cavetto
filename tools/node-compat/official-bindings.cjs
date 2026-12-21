// Spec: docs/specs/node-compat.md
// Only used for upstream --expose-internals probes. Keep numeric fills on the guest implementation.
const inspect = require('node:util').inspect;
const realFill = Buffer.prototype.fill;
const rangeErr = () => Object.assign(new RangeError("Index out of range"), {code: "ERR_OUT_OF_RANGE"});
exports.codes = {ERR_OUT_OF_RANGE: class extends RangeError {
  constructor(name, range, value) {
    super(`The value of "${name}" is out of range. It must be ${range}. Received ${inspect(value)}`);
    this.code = "ERR_OUT_OF_RANGE";
  }
}};
let binding;
exports.internalBinding = name => {
  if (name === 'buffer') return binding ??= {
    fill(buf, value, start, end) {
      if (typeof value !== 'number') throw Object.assign(new Error(`HARNESS_UNSUPPORTED: buffer.fill value ${inspect(value)}`), {code: 'HARNESS_UNSUPPORTED'});
      if (start < 0 || start > buf.length) throw rangeErr();
      if (end < 0 || end > buf.length) throw rangeErr();
      realFill.call(buf, value, start, end);
    }
  };
  if (name === 'fs') return require('fs')[Symbol.for('cavetto.fs.binding')];
  throw Object.assign(new Error(`HARNESS_UNSUPPORTED: binding ${name}`), {code: 'HARNESS_UNSUPPORTED'});
};
