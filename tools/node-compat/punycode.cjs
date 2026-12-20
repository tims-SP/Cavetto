// Spec: docs/specs/node-compat.md
// Node exposes the 2.1.0 builtin API. Keep the dependency's own version
// and its internal use for IDNA conversions independent of this adapter.
const codec = require("punycode/");
function checkInput(input, property) {
  if (input == null) throw new TypeError("Cannot read properties of "+input+" (reading '"+property+"')");
}
function checkDomain(domain) {
  checkInput(domain, "split");
  if (typeof domain !== "string" && !("split" in Object(domain))) {
    throw new TypeError("domain.split is not a function");
  }
}
module.exports = {
  version: "2.1.0",
  ucs2: {
    decode: function ucs2decode(string) {
      checkInput(string, "length");
      return codec.ucs2.decode(string);
    },
    encode: function ucs2encode(points) {
      const values = [...points];
      for (let i=0;i<values.length;i++) {
        const point = +values[i];
        if (!Number.isInteger(point) || point < 0 || point > 0x10ffff) {
          throw new RangeError("Invalid code point "+point);
        }
        values[i] = point;
      }
      return codec.ucs2.encode(values);
    }
  },
  decode(input) {
    checkInput(input, "length");
    if (typeof input !== "string" && !("lastIndexOf" in Object(input))) {
      throw new TypeError("input.lastIndexOf is not a function");
    }
    return codec.decode(input);
  },
  encode(input) {
    checkInput(input, "length");
    return codec.encode(input);
  },
  toASCII(domain) {
    checkDomain(domain);
    return codec.toASCII(domain);
  },
  toUnicode(domain) {
    checkDomain(domain);
    return codec.toUnicode(domain);
  }
};
