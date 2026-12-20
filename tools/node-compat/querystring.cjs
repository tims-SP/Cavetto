// Pure URL form codec. Null prototype prevents special-key prototype mutation.
const {Buffer}=require('buffer');
const nibble=code=>code>=48&&code<=57?code-48:code>=65&&code<=70?code-55:code>=97&&code<=102?code-87:-1;
function unescapeBuffer(value,spaces=false){
 const result=Buffer.alloc(value.length);
 let n=0;
 for(let i=0;i<value.length;i++){
  let code=value.charCodeAt(i);
  if(code===43&&spaces)code=32;
  else if(code===37&&i+2<value.length){
   const hi=nibble(value.charCodeAt(i+1)),lo=nibble(value.charCodeAt(i+2));
   if(hi>=0&&lo>=0){code=hi*16+lo;i+=2}
  }
  result[n++]=code;
 }
 return result.subarray(0,n);
}
function unescape(value,spaces){try{return decodeURIComponent(value)}catch{return unescapeBuffer(value,spaces).toString()}}
function escape(value){
 if(typeof value==='symbol')throw new TypeError('Cannot convert a Symbol value to a string');
 const input=typeof value==='object'&&value!==null?String(value):''+value;
 // Node combines a surrogate and the following UTF-16 code unit even for
 // malformed pairs. A trailing surrogate is an ERR_INVALID_URI.
 const text=input.replace(/[\ud800-\udfff][\s\S]?/g,pair=>{
  if(pair.length<2)throw Object.assign(new URIError('URI malformed'),{code:'ERR_INVALID_URI'});
  return String.fromCodePoint(0x10000+((pair.charCodeAt(0)&1023)<<10)+(pair.charCodeAt(1)&1023));
 });
 return encodeURIComponent(text);
}
function getCodec(options, name) {
  if (options == null || typeof options !== 'object') return undefined;
  const fn = options[name];
  return typeof fn === 'function' ? fn : undefined;
}

function parse(input, sep, eq, options) {
  const out = Object.create(null);
  if (typeof input !== 'string' || input.length === 0) return out;
  sep = String(sep || '&') || '&';
  eq = String(eq || '=') || '=';

  const decode = getCodec(options, 'decodeURIComponent');
  const custom = decode !== undefined && decode !== unescape;
  // Preserve empty fields without invoking user code. Custom decoders get
  // encoded spaces, and failures fall back independently for each field.
  const decodeField = src => {
    if (!src) return '';
    const prepared = src.replace(/\+/g, custom ? '%20' : ' ');
    if (custom) {
      try { return decode(prepared); } catch {}
    }
    return unescape(prepared);
  };

  const maxKeys = options != null && typeof options === 'object' && typeof options.maxKeys === 'number'
    ? options.maxKeys
    : 1000;
  const hasLimit = maxKeys > 0 && Number.isInteger(maxKeys);
  let count = 0;

  let start = 0;
  const len = input.length;
  while (start <= len) {
    if (hasLimit && count >= maxKeys) break;
    let end = input.indexOf(sep, start);
    if (end < 0) end = len;
    const part = input.slice(start, end);
    const next = end + sep.length;
    start = next;
    count++;
    if (part.length === 0) continue;

    const at = part.indexOf(eq);
    let rawKey, rawValue;
    if (at < 0) {
      rawKey = part;
      rawValue = '';
    } else {
      rawKey = part.slice(0, at);
      rawValue = part.slice(at + eq.length);
    }

    const key = decodeField(rawKey);
    const value = decodeField(rawValue);

    const existing = out[key];
    if (existing === undefined) {
      out[key] = value;
    } else if (Array.isArray(existing)) {
      existing.push(value);
    } else {
      out[key] = [existing, value];
    }
  }
  return out;
}

function stringifyValue(value) {
  if (typeof value === 'string') return value;
  if (typeof value === 'boolean' || typeof value === 'bigint') return String(value);
  if (typeof value === 'number' && Number.isFinite(value)) return String(value);
  return '';
}

function stringify(obj, sep, eq, options) {
  sep = sep || '&';
  eq = eq || '=';
  if (obj == null || typeof obj !== 'object') return '';
  const encode = getCodec(options, 'encodeURIComponent') || escape;
  const encodeField = v => {
    const res = encode(v);
    return typeof res === 'string' ? res : '' + res;
  };
  const parts = [];
  const keys = Object.keys(obj);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    const value = obj[key];
    const prefix = encodeField(key) + eq;
    if (Array.isArray(value)) {
      for (let j = 0; j < value.length; j++) {
        parts.push(prefix + encodeField(stringifyValue(value[j])));
      }
    } else {
      parts.push(prefix + encodeField(stringifyValue(value)));
    }
  }
  return parts.join(sep);
}

const exportsObj = { escape, unescape, unescapeBuffer, parse, decode: parse, stringify, encode: stringify };
module.exports = exportsObj;
