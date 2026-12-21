// Explicitly limited Node surfaces needed at import-time by audited drivers.
// No filesystem/network fallback or fake success for unsupported I/O.
const unsupported=()=>{const e=Error('ENOTSUP: capability not installed');e.code='ENOTSUP';throw e};
const diagnostics = require("./diagnostics.ts");
module.exports={os:{endianness:()=>new Uint8Array(new Uint16Array([1]).buffer)[0]?'LE':'BE',homedir:()=>'/app',hostname:()=> 'cavetto',platform:()=> 'cavetto',EOL:'\n'},diagnostics,async_hooks:require('./async-hooks.cjs'),unsupported};
