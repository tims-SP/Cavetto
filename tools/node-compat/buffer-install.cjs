// Spec: docs/specs/node-compat.md
// Install the constructor before encoding captures Buffer.from and publishes
// the global. All later imports and instances use the same prototype.
const buffer = require("buffer");
// buffer@6 closes over its own from(), bypassing the Node ArrayBuffer checks.
function validateSize(size) {
  if (typeof size === "number" && (!Number.isFinite(size) || size < 0 || size > Number.MAX_SAFE_INTEGER)) throw require('./buffer-read.ts').outOfRange("size",">= 0 && <= 9007199254740991",size);
}
function legacyBuffer(target,args) {
  if (typeof args[0] === "number" && typeof args[1] === "string") throw Object.assign(TypeError('The "string" argument must be of type string. Received '+require('./argument-errors.ts').received(args[0])),{code:"ERR_INVALID_ARG_TYPE"});
  validateSize(args[0]);
  if (args[0] instanceof ArrayBuffer) return target.from(...args);
  return Reflect.apply(target,undefined,args);
}
buffer.Buffer = new Proxy(buffer.Buffer,{
  apply(target,receiver,args) { return legacyBuffer(target,args); },
  construct:legacyBuffer,
});
{
  const sizes = {
    apply(target,receiver,args) {
      validateSize(args[0]);
      return Reflect.apply(target,receiver,args);
    },
  };
  for (const name of ["alloc","allocUnsafe","allocUnsafeSlow"]) buffer.Buffer[name] = new Proxy(buffer.Buffer[name],sizes);
}
Object.defineProperty(buffer.Buffer,"name",{value:"Buffer",configurable:true});
buffer.Buffer.prototype.constructor = buffer.Buffer;
// buffer@6 enforces its own typed-array cap. The string bound comes from
// JS::MaxStringLength in SpiderMonkey 153 (js/public/String.h).
buffer.kStringMaxLength = 2 ** 30 - 2;
Object.defineProperty(buffer,"constants",{enumerable:true,value:Object.defineProperties({},{
  MAX_LENGTH:{value:buffer.kMaxLength,enumerable:true},
  MAX_STRING_LENGTH:{value:buffer.kStringMaxLength,enumerable:true},
})});
require("./host-globals.cjs").installEncoding();
require("./buffer-read.ts").installBufferRead(buffer.Buffer);
require("./buffer-write.ts").installBufferWrite(buffer.Buffer);
require("./buffer-fill.ts").installBufferFill(buffer.Buffer);
require("./buffer-inspect.ts").installBufferInspect(buffer);
module.exports = buffer;
