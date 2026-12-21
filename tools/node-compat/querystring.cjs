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
// String-hint conversion keeps the error stable across hosts while propagating
// exceptions thrown inside application-defined conversion hooks.
function primitiveString(value) {
  const convert = value[Symbol.toPrimitive];
  const hooks = convert == null ? ['toString', 'valueOf'] : [Symbol.toPrimitive];
  for (const key of hooks) {
    const fn = key === Symbol.toPrimitive ? convert : value[key];
    if (typeof fn !== 'function') continue;
    const text = Reflect.apply(fn, value, key === Symbol.toPrimitive ? ['string'] : []);
    if (text === null || (typeof text !== 'object' && typeof text !== 'function')) return '' + text;
  }
  throw new TypeError('Cannot convert object to primitive value');
}
function escape(value){
 if(typeof value==='symbol')throw new TypeError('Cannot convert a Symbol value to a string');
 const input=typeof value==='object'&&value!==null?primitiveString(value):''+value;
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

  const decode = getCodec(options, 'decodeURIComponent') || exportsObj.unescape;
  const custom = decode !== unescape;
  // Characters that are part of a prospective delimiter are literal if
  // the match fails. Record only spaces and escaped bytes seen as data.
  const space = custom ? '%20' : ' ';
  let start = 0;
  let pieces = '';
  let hex = 0;
  const finish = end => {
    const raw = pieces + input.slice(start, end);
    const encoded = hex === 3;
    pieces = '';
    hex = 0;
    if (!raw || (!custom && !encoded)) return raw;
    try { return decode(raw); } catch { return exportsObj.unescape(raw, true); }
  };

  const maxKeys = options != null && typeof options === 'object' && typeof options.maxKeys === 'number'
    ? options.maxKeys
    : 1000;
  const hasLimit = maxKeys > 0 && Number.isInteger(maxKeys);
  let count = 0;

  const len = input.length;
  const sepLen = sep.length;
  const eqLen = eq.length;

  let key;
  let inValue = false;
  const emit = end => {
    if (!inValue && start === end && pieces === '') return;
    const last = finish(end);
    if (!inValue) key = last;
    const value = inValue ? last : '';
    inValue = false;
    const existing = out[key];
    if (existing === undefined) {
      out[key] = value;
    } else if (Array.isArray(existing)) {
      existing.push(value);
    } else {
      out[key] = [existing, value];
    }
  };

  let sepIndex = 0;
  let eqIndex = 0;

  // Separators take precedence over the assignment token. A failed prefix
  // remains part of the field and is not rescanned for overlapping matches.
  for (let i = 0; i < len; i++) {
    if (input[i] === sep[sepIndex]) {
      if (++sepIndex === sepLen) {
        emit(i - sepLen + 1);
        if (hasLimit && ++count === maxKeys) return out;
        start = i + 1;
        sepIndex = eqIndex = 0;
      }
      continue;
    }
    sepIndex = 0;
    if (!inValue && input[i] === eq[eqIndex]) {
      if (++eqIndex === eqLen) {
        key = finish(i - eqLen + 1);
        inValue = true;
        start = i + 1;
      }
      continue;
    }
    eqIndex = 0;
    if (input[i] === '+') {
      pieces += input.slice(start, i) + space;
      start = i + 1;
      if (!inValue && hex < 3) hex = 0;
    } else if (!custom && hex < 3) {
      if (input[i] === '%') hex = 1;
      else if (hex) hex = nibble(input.charCodeAt(i)) < 0 ? 0 : hex + 1;
    }
  }
  emit(len);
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
  const encode = getCodec(options, 'encodeURIComponent') || exportsObj.escape;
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
