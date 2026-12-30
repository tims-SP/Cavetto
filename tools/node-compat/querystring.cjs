// Pure URL form codec. Null prototype prevents special-key prototype mutation.
const {Buffer}=require('buffer');
const nibble=code=>code>=48&&code<=57?code-48:code>=65&&code<=70?code-55:code>=97&&code<=102?code-87:-1;
const stringIndexOf=Function.prototype.call.bind(String.prototype.indexOf);
const stringCharCodeAt=Function.prototype.call.bind(String.prototype.charCodeAt);
const stringSlice=Function.prototype.call.bind(String.prototype.slice);
function unescapeBuffer(value,spaces=false){
 if(stringIndexOf(value,'%')===-1&&(!spaces||stringIndexOf(value,'+')===-1)){
  return Buffer.from(value,'latin1');
 }
 const result=Buffer.alloc(value.length);
 let i=0,n=0;
 const maxLength=value.length-2;
 let hasHex=false;
 while(i<value.length){
  let code=stringCharCodeAt(value,i);
  if(code===43&&spaces){
   result[n++]=32;
   i++;
   continue;
  }
  if(code===37&&i<maxLength){
   code=stringCharCodeAt(value,++i);
   const hi=nibble(code);
   if(hi<0){
    result[n++]=37;
    continue;
   }
   const lo=nibble(stringCharCodeAt(value,++i));
   if(lo<0){
    result[n++]=37;
    i--;
   }else{
    hasHex=true;
    code=hi*16+lo;
   }
  }
  result[n++]=code;
  i++;
 }
 return hasHex?result.subarray(0,n):result;
}
function unescape(value,spaces){try{return decodeURIComponent(value)}catch{return exportsObj.unescapeBuffer(value,spaces).toString()}}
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

function parse(input, sep, eq, options) {
  const out = Object.create(null);
  if (typeof input !== 'string' || input.length === 0) return out;
  // Getters can observe the default scanner's option checks before the general parser.
  const fastPath = (sep === undefined || sep === '&') && (eq === undefined || eq === '=') &&
    exportsObj.unescape === unescape &&
    (!options || (options.maxKeys === undefined && options.decodeURIComponent === undefined));
  sep = sep ? String(sep) : '&';
  eq = eq ? String(eq) : '=';

  let maxKeys = 1000;
  let decode = unescape;
  if (!fastPath) {
    if (options && typeof options.maxKeys === 'number') {
      maxKeys = options.maxKeys > 0 ? options.maxKeys : -1;
    }
    decode = exportsObj.unescape;
    if (options && typeof options.decodeURIComponent === 'function') {
      decode = options.decodeURIComponent;
    }
  }
  const custom = decode !== unescape;
  // Characters that are part of a prospective delimiter are literal if
  // the match fails. Record only spaces and escaped bytes seen as data.
  const space = custom ? '%20' : ' ';
  let start = 0;
  let pieces = '';
  let hex = 0;
  const finish = end => {
    const raw = pieces + stringSlice(input, start, end);
    const encoded = hex === 3;
    pieces = '';
    hex = 0;
    if (!raw || (!custom && !encoded)) return raw;
    try { return decode(raw); } catch { return exportsObj.unescape(raw, true); }
  };


  const len = input.length;
  const sepLen = sep.length;
  const eqLen = eq.length;

  let key = '';
  let inValue = eqLen === 0;
  const emit = end => {
    'use strict';
    if (!inValue && start === end && pieces === '') return;
    const last = finish(end);
    if (!inValue) key = last;
    const value = inValue ? last : '';
    inValue = eqLen === 0;
    if (out[key] === undefined) {
      out[key] = value;
    } else {
      const existing = out[key];
      if (existing.pop) {
        existing[existing.length] = value;
      } else {
        out[key] = [existing, value];
      }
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
        if (--maxKeys === 0) return out;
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
      pieces += stringSlice(input, start, i) + space;
      start = i + 1;
      if (!inValue && hex < 3) hex = 0;
    } else if (!custom && hex < 3) {
      if (input[i] === '%') hex = 1;
      else if (hex) hex = nibble(input.charCodeAt(i)) < 0 ? 0 : hex + 1;
    }
  }
  if (eqLen === 0 && start === len) return out;
  emit(inValue && sepLen === 0 ? start : len);
  return out;
}

const abs = Math.abs;
const numberIsFinite = Number.isFinite;

function stringifyValue(value) {
  if (typeof value === 'string') return value;
  if (typeof value === 'boolean' || typeof value === 'bigint') return '' + value;
  if (typeof value === 'number' && numberIsFinite(value)) return '' + value;
  return '';
}

function stringify(obj, sep, eq, options) {
  sep = sep || '&';
  eq = eq || '=';
  let encode = exportsObj.escape;
  if (options && typeof options.encodeURIComponent === 'function') {
    encode = options.encodeURIComponent;
  }
  const convert = encode === escape ? value => {
    if (typeof value === 'string') return value.length ? encode(value) : '';
    if (typeof value === 'number' && numberIsFinite(value)) {
      return abs(value) < 1e21 ? '' + value : encode('' + value);
    }
    if (typeof value === 'bigint') return '' + value;
    if (typeof value === 'boolean') return value ? 'true' : 'false';
    return '';
  } : value => encode(stringifyValue(value));
  if (obj == null || typeof obj !== 'object') return '';
  let result = '';
  const keys = Object.keys(obj);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    const value = obj[key];
    const prefix = convert(key) + eq;
    if (Array.isArray(value)) {
      const len = value.length;
      if (len === 0) continue;
      if (result) result += sep;
      for (let j = 0; j < len; j++) {
        if (j) result += sep;
        result += prefix;
        result += convert(value[j]);
      }
    } else {
      if (result) result += sep;
      result += prefix;
      result += convert(value);
    }
  }
  return result;
}

const exportsObj = { escape, unescape, unescapeBuffer, parse, decode: parse, stringify, encode: stringify };
module.exports = exportsObj;
