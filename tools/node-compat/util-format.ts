// Spec: docs/specs/node-compat.md
import {inspect, types, type InspectOptions} from "node:util";

const defaults = {colors:false,depth:2,numericSeparator:false,showHidden:false,customInspect:true};
const legacyInspect = inspect;
const objectKeys = Object.keys;
const defaultOptions = legacyInspect.defaultOptions ?? defaults;

function numeric(value:number | bigint, options: InspectOptions) {
  const raw = Object.is(value,-0) ? "-0" : String(value);
  const suffix = typeof value === "bigint" ? "n" : "";
  if (!(options.numericSeparator ?? defaultOptions.numericSeparator) || raw.includes("e")) return raw+suffix;
  const [integer="",fraction] = raw.split(".");
  return integer.replace(/\B(?=(\d{3})+(?!\d))/g,"_") +
    (fraction ? "."+fraction.replace(/\d{3}(?=\d)/g,"$&_") : "") + suffix;
}

const custom=Symbol.for("nodejs.util.inspect.custom");
const arrayBufferByteLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength")!.get!;
const sharedArrayBufferByteLength = typeof SharedArrayBuffer === "undefined" ? undefined :
  Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, "byteLength")!.get!;
const arrayBufferDetached = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "detached")?.get;
const typedArrayPrototype = Object.getPrototypeOf(Uint8Array.prototype);
const typedArrayLength = Object.getOwnPropertyDescriptor(typedArrayPrototype, "length")!.get!;
const typedArrayTag = Object.getOwnPropertyDescriptor(typedArrayPrototype, Symbol.toStringTag)!.get!;

function isBinaryBuffer(value: unknown) {
  return value instanceof ArrayBuffer || (typeof SharedArrayBuffer !== "undefined" && value instanceof SharedArrayBuffer);
}

function displayBuffer(value: unknown, options: InspectOptions): string | undefined {
  if (!value || typeof value !== "object") return undefined;
  const isArrayBuffer = value instanceof ArrayBuffer;
  const isShared = typeof SharedArrayBuffer !== "undefined" && value instanceof SharedArrayBuffer;
  if (!isArrayBuffer && !isShared) return undefined;
  const getter = isShared ? sharedArrayBufferByteLength : arrayBufferByteLength;
  if (!getter) return undefined;
  let length: number;
  try { length = Reflect.apply(getter, value, []); }
  catch { return undefined; } // A forged prototype has no internal buffer slot.
  if ((options.depth ?? 2) < 0) return isShared ? "[SharedArrayBuffer]" : "[ArrayBuffer]";
  const name = isShared ? "SharedArrayBuffer" : "ArrayBuffer";
  const detached = isArrayBuffer && arrayBufferDetached && Reflect.apply(arrayBufferDetached, value, []) === true;
  const limit = options.maxArrayLength === null ? Infinity : options.maxArrayLength ?? 100;
  if (limit < 0 && !detached) {
    throw Object.assign(new RangeError("Index out of range"), {code:"ERR_OUT_OF_RANGE"});
  }
  const colors = options.colors === true;
  let contents = "";
  if (!detached) {
    const count = Math.trunc(Math.min(length, limit));
    if (length === 0) contents = "<>";
    else {
      const bytes = new Uint8Array(value, 0, count);
      const parts: string[] = [];
      for (let i = 0; i < bytes.length; i++) parts.push(bytes[i]!.toString(16).padStart(2, "0"));
      contents = "<" + parts.join(" ");
      if (length > limit) {
        const rest = length - count;
        contents += " ... " + rest + " more byte" + (rest === 1 ? "" : "s");
      }
      contents += ">";
    }
  }
  const byteLabel = colors ? "\x1b[32m[byteLength]\x1b[39m" : "[byteLength]";
  const byteValue = colors ? stylizeWithColor(String(length), "number") : String(length);
  const contentsLabel = colors ? stylizeWithColor("[Uint8Contents]", "special") : "[Uint8Contents]";
  const extras: string[] = [];

  for (const key of Reflect.ownKeys(value)) {
    const d = Object.getOwnPropertyDescriptor(value, key);
    if (!d || (!d.enumerable && !options.showHidden)) continue;
    const label = typeof key === "symbol" ? "[" + display(key,options) + "]" :
      !d.enumerable ? "[" + key + "]" : /^[a-zA-Z_$][\w$]*$/.test(key) ? key : display(key,options);
    if (!("value" in d)) {
      const text = accessorText(value,d,options,result=>
        result === value ? "[Circular]" : display(result,{...options,getters:false}));
      extras.push(label + ": " + text);
      continue;
    }
    if (d.value && typeof d.value === "object") return undefined;
    extras.push(label + ": " + display(d.value, options));
  }
  if (options.sorted) extras.sort(typeof options.sorted === "function" ? options.sorted : undefined);
  // Node includes SharedArrayBuffer's own prototype descriptors in hidden mode.
  if (isShared && options.showHidden) {
    const proto = SharedArrayBuffer.prototype;
    for (const key of Reflect.ownKeys(proto)) {
      if (Object.hasOwn(value,key)) continue;
      const d = Object.getOwnPropertyDescriptor(proto,key);
      if (!d || typeof d.value === "function") continue;
      const label = typeof key === "symbol" ? display(key,options) : key;
      const text = d.get ? (colors ? "\x1b[36m[Getter]\x1b[39m" : "[Getter]") : display(d.value,options);
      const field = "[" + label + "]: " + text;
      extras.push(colors ? "\x1b[2m" + field + "\x1b[22m" : field);
    }
  }
  const entries = [detached ? "(detached)" : contentsLabel + ": " + contents, byteLabel + ": " + byteValue, ...extras];
  const line = name + " { " + entries.join(", ") + " }";
  const visible = colors ? line.replace(/\x1b\[\d+m/g, "") : line;
  // Node reserves space for the nested contents when deciding where to wrap.
  if (options.compact !== false && !line.includes("\n") && visible.length + 9 <= (options.breakLength ?? 80)) return line;
  return name + " {\n  " + entries.join(",\n  ") + "\n}";
}

function accessorText(obj: object, d: PropertyDescriptor, options: InspectOptions, format: (item:unknown)=>string) {
  const {getters,colors} = options;
  const style = (text:string) => colors ? "\x1b[36m"+text+"\x1b[39m" : text;
  if (!d.get) return style("[Setter]");
  const label = d.set ? "Getter/Setter" : "Getter";
  if (getters!==true && getters!==(d.set ? "set" : "get")) return style("["+label+"]");
  let result: unknown;
  try { result=Reflect.apply(d.get,obj,[]); }
  catch(error) { return "["+label+": <Inspection threw ("+(typeof error==="string"?display(error,options):String(error))+")>]"; }
  const text = format(result);
  return result && typeof result==="object" ? style("["+label+"]")+" "+text : "["+label+": "+text+"]";
}

function displayGetters(value: unknown, options: InspectOptions): string | undefined {
  const getters = options.getters;
  if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
  const hasBuffers = Object.getPrototypeOf(value)===Object.prototype &&
    objectKeys(value).some(key=>isBinaryBuffer(Object.getOwnPropertyDescriptor(value,key)?.value));
  if (!getters && !options.showHidden && !hasBuffers) return undefined;
  const hidden = options.showHidden === true;
  // Preserve dedicated formatting of intrinsic objects with native accessors.
  const prototype = Object.getPrototypeOf(value);
  const ctor = prototype && Object.getOwnPropertyDescriptor(prototype,"constructor")?.value;
  if (typeof ctor==="function" && ctor!==Object && Function.prototype.toString.call(ctor).includes("[native code]")) return undefined;
  let hiddenAccessor = false;
  const depthLimit = options.depth === null ? Infinity : options.depth ?? 2;
  const breakLength = options.breakLength ?? 80;
  const active = new Set<object>();
  const referenced = new Map<object,number>();

  function descriptors(obj:object) {
    const fields = new Map<string|symbol,PropertyDescriptor>();
    const seen = new Set<string|symbol>();
    const chain = new Set<object>();
    for (let p:object|null=obj; p && p!==Object.prototype; p=Object.getPrototypeOf(p)) {
      if (chain.has(p)) break;
      chain.add(p);
      for (const key of Reflect.ownKeys(p)) {
        const d = Object.getOwnPropertyDescriptor(p,key);
        if (d && !("value" in d)) hiddenAccessor = true;
        if (seen.has(key)) continue;
        seen.add(key);
        if (!d || (!hidden && !d.enumerable) || (p!==obj && "value" in d)) continue;
        fields.set(key,d);
      }
      if (!hidden) break;
    }
    return fields;
  }
  const fields = descriptors(value);
  if (!hiddenAccessor && !hasBuffers) return undefined;

  function format(item:unknown, depth:number):string {
    if (!item || typeof item!=="object") return display(item,options);
    if (active.has(item)) {
      if (!referenced.has(item)) referenced.set(item,referenced.size+1);
      return "[Circular *"+referenced.get(item)+"]";
    }
    if (depth<0) return Array.isArray(item) ? "[Array]" : "[Object]";
    if (Array.isArray(item) || ArrayBuffer.isView(item) || isBinaryBuffer(item) ||
        (options.customInspect !== false && custom in item)) return display(item,{...options,depth});
    return render(item,depth,descriptors(item));
  }

  function render(obj:object,depth:number,descs:Map<string|symbol,PropertyDescriptor>):string {
    active.add(obj);
    const proto = Object.getPrototypeOf(obj);
    const ctor = proto && Object.getOwnPropertyDescriptor(proto, "constructor")?.value;
    const name = typeof ctor === "function" ? ctor.name : "";
    const prefix = !proto ? "[Object: null prototype] " : name && name!=="Object" ? name+" " : "";
    const parts = [];
    for (const [key,d] of descs) {
      const label = typeof key==="symbol" || !d.enumerable ? "["+String(key)+"]" :
        /^[a-zA-Z_$][\w$]*$/.test(key) ? key : display(key,{...options,colors:false});
      parts.push(label+": "+("value" in d ? format(d.value,depth-1) : accessorText(obj,d,options,result=>format(result,depth-1))));
    }
    active.delete(obj);
    const start=(referenced.has(obj) ? "<ref *"+referenced.get(obj)+"> " : "")+prefix;
    if (!parts.length) return start+"{}";
    const single=start+"{ "+parts.join(", ")+" }";
    if (options.compact !== false && !single.includes("\n") && single.length<=breakLength) return single;
    return start+"{\n  "+parts.join(",\n").replaceAll("\n","\n  ")+"\n}";
  }
  return render(value,depthLimit,fields);
}

function inspectSpecial(value: unknown, options: InspectOptions): string | undefined {
  if (!(value instanceof Date || value instanceof RegExp) || options.showHidden) return undefined;
  const proto = Object.getPrototypeOf(value);
  const ctor = proto && Object.getOwnPropertyDescriptor(proto, "constructor")?.value;
  const name = typeof ctor === "function" && ctor !== Date && ctor !== RegExp ? ctor.name : "";
  let base: string;
  try {
    if (value instanceof Date) {
      const time = Date.prototype.getTime.call(value);
      base = Number.isFinite(time) ? Date.prototype.toISOString.call(value) : "Invalid Date";
    } else if (value instanceof RegExp) {
      const source = Object.getOwnPropertyDescriptor(RegExp.prototype,"source")!.get!.call(value);
      base = "/" + source + "/" + value.flags;
    } else return undefined;
  } catch {
    return shallow(value,options);
  }
  const prefix = name ? name + " " : "";
  const parts: string[] = [];
  for (const key of Reflect.ownKeys(value)) {
    const d = Object.getOwnPropertyDescriptor(value, key);
    if (!d?.enumerable) continue;
    if (!("value" in d) || d.value && typeof d.value === "object") return undefined;
    const label = typeof key === "symbol" ? String(key) :
      /^[a-zA-Z_$][\w$]*$/.test(key) ? key : display(key, {...options, colors: false});
    const text = display(d.value, options);
    parts.push(label + ": " + text);
  }
  if (!parts.length) return prefix + base;
  const start = prefix + base + " {";
  const single = start + " " + parts.join(", ") + " }";
  const breakLength = options.breakLength ?? 80;
  if (options.compact !== false && !single.includes("\n") && single.length <= breakLength) return single;
  return start + "\n  " + parts.join(",\n").replaceAll("\n", "\n  ") + "\n}";
}

function compactBytes(value: Uint8Array, length: number): string {
  // Inspect existing elements without invoking a species constructor.
  const entries: string[] = [];
  for (let i = 0; i < Math.min(length, 100); i++) entries.push(String(value[i]));
  const header = "Uint8Array(" + length + ") [";
  if (length === 0) return header + "]";
  if (entries.length <= 6) return header + " " + entries.join(", ") + " ]";
  const count = entries.length;
  const truncated = length - count;
  const widths = entries.map((entry) => entry.length);
  const maxWidth = Math.max(...widths) + 2;
  const total = widths.reduce((sum, width) => sum + width + 2, 0);
  const bias = Math.max(maxWidth - 3 - Math.sqrt(maxWidth - total / (count + Number(truncated > 0))), 1);
  const columns = Math.min(Math.round(Math.sqrt((2.5 * count) / bias)), Math.floor(80 / maxWidth), 12);
  const rows: string[] = [];
  const sizes = new Array<number>(columns).fill(0);
  widths.forEach((width, i) => {
    const column = i % columns;
    sizes[column] = Math.max(sizes[column]!, width);
  });
  for (let start = 0; start < count; start += columns) {
    const row = entries.slice(start, start + columns);
    rows.push(row.map((entry, i) => entry.padStart(sizes[i]!)).join(", "));
  }
  const body = rows.join(",\n  ");
  const tail = truncated > 0 ? ",\n  ... " + truncated + " more item" + (truncated === 1 ? "" : "s") : "";
  return header + "\n  " + body + tail + "\n]";
}


function displayTypedArray(value: unknown, options: InspectOptions): string | undefined {
  if (!ArrayBuffer.isView(value) || value instanceof DataView || options.compact !== false ||
      options.customInspect !== false || options.showHidden) return undefined;
  const array = value as unknown as ArrayLike<number | bigint>;
  const tag = typedArrayTag.call(value);
  if (tag === undefined) return undefined;
  const length: number = typedArrayLength.call(value);
  const buffer = Buffer.isBuffer(value);
  const header = (buffer ? "Buffer(" + length + ") [" + tag + "]" : String(tag) + "(" + length + ")") + " [";
  const limit = Math.max(0, options.maxArrayLength === null ? Infinity : options.maxArrayLength ?? 100);
  const nested = {...options, depth: options.depth == null ? options.depth : options.depth - 1};
  const parts: string[] = [];
  const count = Math.min(length, limit);
  // Node 24 uses the intrinsic length to bound access but the public length
  // to calculate the truncation label.
  const remaining = array.length - count;
  for (let i = 0; i < count; i++) parts.push(display(array[i], nested));
  if (remaining > 0) parts.push("... " + remaining + " more item" + (remaining > 1 ? "s" : ""));
  const extras: string[] = [];
  for (const key of Reflect.ownKeys(value)) {
    if (typeof key === "string" && /^(0|[1-9]\d*)$/.test(key) && Number(key) < length) continue;
    const d = Object.getOwnPropertyDescriptor(value, key);
    if (!d?.enumerable) continue;
    if (!("value" in d)) return undefined;
    if (d.value && typeof d.value === "object") return undefined;
    const label = typeof key === "symbol" ? "[" + display(key, options) + "]" : /^[a-zA-Z_$][\w$]*$/.test(key) ? key : display(key, options);
    extras.push(label + ": " + display(d.value, nested));
  }
  if (options.sorted) extras.sort(typeof options.sorted === "function" ? options.sorted : undefined);
  parts.push(...extras);
  if (!parts.length) return header + "]";
  return header + "\n  " + parts.join(",\n  ") + "\n]";
}

function displayExpanded(value: unknown, options: InspectOptions): string | undefined {
  if (options.compact !== false || options.colors || options.showHidden) return undefined;
  const depthLimit = options.depth === null ? Infinity : options.depth ?? 2;
  const maxArrayLength = options.maxArrayLength === null ? Infinity : options.maxArrayLength ?? 100;
  const active = new Set<object>();

  function format(item: unknown, depth: number): string | undefined {
    if (typeof item === "function") return undefined;
    if (typeof item==="string" && item.length>76 && item.includes("\n")) {
      return item.split(/(?<=\n)/).map(part=>{
        const rendered=display(part,options);
        if (!part.includes("'") || part.includes('"') || !rendered.startsWith("'")) return rendered;
        return '"'+rendered.slice(1,-1).replaceAll("\\'", "'")+'"';
      }).join(" +\n  ");
    }
    if (item === null || typeof item !== "object") return display(item,options);
    if (options.customInspect !== false && custom in item) return undefined;
    if (active.has(item) || active.size >= 64) return undefined;
    if(item instanceof Date || item instanceof RegExp || item instanceof Set || item instanceof Map ||
       ArrayBuffer.isView(item) || isBinaryBuffer(item)) return undefined;
    const array = Array.isArray(item);
    const proto = Object.getPrototypeOf(item);
    let prefix = proto === null ? "[Object: null prototype] " : "";
    if (array && proto!==Array.prototype) return undefined;
    if (!array && proto!==Object.prototype && proto!==null) {
      const ctor=Object.getOwnPropertyDescriptor(proto,"constructor")?.value;
      if (typeof ctor!=="function" || !ctor.name) return undefined;
      if (item instanceof Error) {
        const message=Object.getOwnPropertyDescriptor(item,"message")?.value;
        if (typeof message!=="string" || Object.hasOwn(item,"cause")) return undefined;
        prefix="["+ctor.name+": "+message+"] ";
      } else {
        if (Function.prototype.toString.call(ctor).includes("[native code]") || Symbol.toStringTag in item) return undefined;
        prefix=ctor.name+" ";
      }
    }
    if (array && item.length>maxArrayLength) return undefined;
    const parts: string[] = [], extras: string[] = [];
    let index = 0;
    function gap(end:number) {
      const count=end-index;
      if (count>0) parts.push("<"+count+" empty item"+(count>1?"s":"")+">");
    }
    active.add(item);
    try {
      for (const key of Reflect.ownKeys(item)) {
        const d = Object.getOwnPropertyDescriptor(item,key);
        if (!d?.enumerable) continue;
        if (!("value" in d)) return undefined;
        if (depth<0) return array ? "[Array]" : "[Object]";
        const text = format(d.value, depth-1);
        if (text===undefined) return undefined;
        if (array && typeof key==="string" && /^(0|[1-9]\d*)$/.test(key) && Number(key)<item.length) {
          gap(Number(key));
          parts.push(text);
          index=Number(key)+1;
        } else {
          const label = typeof key==="symbol" ? String(key) :
            /^[a-zA-Z_$][\w$]*$/.test(key) ? key : display(key,options);
          extras.push(label+": "+text);
        }
      }
      if (array) gap(item.length);
      if (options.sorted) extras.sort(typeof options.sorted==="function" ? options.sorted : undefined);
      if(item instanceof Error && !extras.length) return prefix.trimEnd();
      const content=parts.concat(extras).join(",\n");
      return prefix+(array?"[":"{")+(content?"\n  "+content.replaceAll("\n","\n  ")+"\n":"")+(array?"]":"}");
    } finally {
      active.delete(item);
    }
  }
  return value && typeof value==="object" ? format(value,depthLimit) : undefined;
}

type Collection = Map<unknown, unknown> | Set<unknown>;
const mapSize = Object.getOwnPropertyDescriptor(Map.prototype, "size")!.get!;
const setSize = Object.getOwnPropertyDescriptor(Set.prototype, "size")!.get!;

function stylizeWithColor(text: string, style: keyof typeof inspect.styles) {
  const name = inspectValue.styles[style];
  const color = typeof name === "string" ? inspectValue.colors[name] : undefined;
  return color ? "\x1b[" + color[0] + "m" + text + "\x1b[" + color[1] + "m" : text;
}

function hookOptions(options: InspectOptions) {
  // Hooks receive their own copy. The remaining depth is a separate argument.
  const user: InspectOptions & {stylize?: typeof stylizeWithColor} = {...defaultOptions, ...options};
  return {
    ...user,
    showProxy: user.showProxy ?? false, breakLength: user.breakLength ?? 80,
    compact: user.compact ?? 3, sorted: user.sorted ?? false, getters: user.getters ?? false,
    maxArrayLength: user.maxArrayLength === null ? Infinity : user.maxArrayLength ?? 100,
    maxStringLength: user.maxStringLength === null ? Infinity : user.maxStringLength ?? 10000,
    stylize: user.colors ? stylizeWithColor : user.stylize ?? ((text: string) => text),
  };
}

interface InspectContext {
  options: InspectOptions;
  format?: (collection: Collection, depth: number | null) => string;
}

function displayCollection(value: Collection, options: InspectOptions) {
  const active = new Set<Collection>();
  const references = new Map<Collection, number>();
  const max = options.maxArrayLength === null ? Infinity : Math.max(0, options.maxArrayLength ?? 100);
  const special = (text: string) => options.colors ? "\x1b[36m" + text + "\x1b[39m" : text;

  const context = {options, format};
  function format(collection: Collection, depth: number | null): string {
    if (active.has(collection)) {
      const id = references.get(collection) ?? references.size + 1;
      references.set(collection, id);
      return special("[Circular *" + id + "]");
    }
    const map = collection instanceof Map;
    const kind = map ? "Map" : "Set";
    let size: number;
    try { size = (map ? mapSize : setSize).call(collection); }
    catch { return legacyInspect(collection, options); }
    if ((depth !== null && depth < 0 && size > 0) || active.size >= 64) return special("[" + kind + "]");
    const childDepth = depth === null ? null : depth - 1;
    const nested = {...options, depth: childDepth};
    const render = (item: unknown) => display(item, nested, context);

    active.add(collection);
    const entries: string[] = [];
    // Bound the walk by the initial size even if an inspection hook adds entries.
    const limit = Math.min(size, max) || 0;
    if (map) {
      for (const [key, item] of Map.prototype.entries.call(collection)) {
        if (entries.length >= limit) break;
        entries.push(render(key) + " => " + render(item));
      }
    } else {
      for (const item of Set.prototype.values.call(collection)) {
        if (entries.length >= limit) break;
        entries.push(render(item));
      }
    }
    const remaining = size - entries.length;
    if (remaining > 0) entries.push("... " + remaining + " more item" + (remaining > 1 ? "s" : ""));
    for (const key of Reflect.ownKeys(collection)) {
      const d = Object.getOwnPropertyDescriptor(collection, key);
      if (!d || (!d.enumerable && !options.showHidden)) continue;
      const name = typeof key === "symbol" ? "[" + display(key, options) + "]" : !d.enumerable ? "[" + key + "]" :
        /^[a-zA-Z_$][\w$]*$/.test(key) ? key : display(key, options);
      entries.push(name + ": " + ("value" in d ? render(d.value) : accessorText(collection, d, options, render)));
    }
    active.delete(collection);
    if (options.sorted) entries.sort(typeof options.sorted === "function" ? options.sorted : undefined);
    const ref = references.get(collection);
    const prefix = ref ? special("<ref *" + ref + ">") + " " : "";
    const title = prefix + kind + "(" + size + ")";
    if (!entries.length) return title + " {}";
    const inline = title + " { " + entries.join(", ") + " }";
    const width = options.colors ? inline.replace(/\x1b\[\d+m/g, "").length : inline.length;
    if (options.compact !== false && !inline.includes("\n") && width <= (options.breakLength ?? 80)) return inline;
    return title + " {\n  " + entries.join(",\n").replaceAll("\n", "\n  ") + "\n}";
  }
  return format(value, options.depth === undefined ? 2 : options.depth);
}

export function display(value:unknown, options:InspectOptions, context?:InspectContext, replacements?:Set<object>):string {
  const depth = options.depth === undefined ? 2 : options.depth;
  // Run every replacement at the same depth and retain the active collection
  // path, including when an ordinary object's hook returns its containing Set.
  if(value && (typeof value==="object" || typeof value==="function") && options.customInspect!==false &&
     !replacements?.has(value) && (replacements?.size ?? 0)<64) {
    const hook=Reflect.get(value,custom);
    if (Buffer.isBuffer(value) && typeof hook !== "function") {
      const typed = displayTypedArray(value,{...options,compact:false,customInspect:false});
      if (typed !== undefined) return typed;
    }
    if(typeof hook==="function" && hook!==inspectValue &&
       Object.getOwnPropertyDescriptor(value,"constructor")?.value?.prototype!==value) {
      const user = hookOptions(context?.options ?? options);
      const result:unknown=Reflect.apply(hook,value,[depth,user,inspectValue]);
      if(typeof result==="string") return result;
      if(result!==value) {
        replacements ??= new Set();
        replacements.add(value);
        return display(result,options,context,replacements);
      }
    }
  }
  if (value instanceof Map || value instanceof Set) {
    return context?.format ? context.format(value,depth) : displayCollection(value,options);
  }
  const buffer = displayBuffer(value,options);
  if (buffer !== undefined) return buffer;
  const expanded = displayExpanded(value,options);
  if (expanded!==undefined) return expanded;
  const special = inspectSpecial(value,options);
  if (special !== undefined) return special;
  if (ArrayBuffer.isView(value) && !options.showHidden && !Buffer.isBuffer(value)) {
    const name = typedArrayTag.call(value);
    if (name !== undefined) {
      const length: number = typedArrayLength.call(value);
      if (length === 0 && !Reflect.ownKeys(value).length) return name+"(0) []";
      if (name === "Uint8Array" && value instanceof Uint8Array && Object.getPrototypeOf(value) === Uint8Array.prototype && !options.colors &&
          !options.sorted && (options.compact ?? 3) === 3 && (options.breakLength ?? 80) === 80 &&
          (options.maxArrayLength === undefined || options.maxArrayLength === 100) &&
          Reflect.ownKeys(value).length === length) return compactBytes(value, length);
    }
  }
  const typed = displayTypedArray(value,options);
  if (typed !== undefined) return typed;
  const getters = displayGetters(value,options);
  if (getters!==undefined) return getters;
  // The legacy formatter ignores symbol-based inspection hooks nested
  // in arrays. Preserve descriptors and let it handle sparse or cyclic data.
  if (Array.isArray(value) && value.length && options.customInspect !== false &&
      !options.showHidden && value.length <= (options.maxArrayLength ?? 100) &&
      (options.depth == null || options.depth > 0)) {
    const elements: unknown[] = [];
    for (let i=0;i<value.length;i++) {
      const d = Object.getOwnPropertyDescriptor(value,i);
      if (!d || !("value" in d) || d.value === value) break;
      elements.push(d.value);
    }
    if (elements.length === value.length && objectKeys(value).length === value.length &&
        elements.every(item=>item && typeof item === "object" && custom in item)) {
      const opts = {...options,depth:options.depth == null ? options.depth : options.depth-1};
      const fields = elements.map(item=>display(item,opts,context));
      const inline = "[ " + fields.join(", ") + " ]";
      if (!inline.includes("\n") && inline.length <= (options.breakLength ?? 80)) return inline;
      return "[\n  " + fields.join(",\n").replaceAll("\n","\n  ") + "\n]";
    }
  }
  if (typeof value==="symbol") {
    const text = String(value);
    return options.colors ? stylizeWithColor(text,"symbol") : text;
  }
  if (typeof value==="bigint" || typeof value==="number") {
    const text = numeric(value,options);
    const style = typeof value === "bigint" ? "bigint" : "number";
    return options.colors ? stylizeWithColor(text,style) : text;
  }
  if (options.compact === false && !options.showHidden && value && typeof value === "object" &&
      Object.getPrototypeOf(value) === Object.prototype && objectKeys(value).length &&
      objectKeys(value).every(key => {
        const d = Object.getOwnPropertyDescriptor(value,key);
        return d && "value" in d && (d.value === null || typeof d.value !== "object");
      })) return shallow(value,{...options,breakLength:0});
  if(typeof value==="function" && !value.name && !options.showHidden && !objectKeys(value).length) return "[Function (anonymous)]";
  if(value && typeof value==="object" && options.customInspect===false && Object.getOwnPropertySymbols(value).length &&
      Object.getPrototypeOf(value)===Object.prototype) return shallow(value,options);
  if (value && typeof value==="object" && options.customInspect!==false &&
      (options.depth == null || options.depth >= 2) && flatInspectable(value,options)) return shallow(value,options);
  const result=legacyInspect(value,options);
  if(result.startsWith("{ ") && result.endsWith(" }") && result.includes("\n") && options.compact!==true)
    return "{\n  "+result.slice(2,-2)+"\n}";
  return result;
}

// Decide whether a value can be rendered one level deep without losing
// information: flat arrays with holes or a subclass, null-prototype objects,
// and class instances whose own enumerable fields are all primitives. Built-ins,
// cycles, nested objects, accessors and custom inspection hooks fall back to
// the legacy formatter.
function flatInspectable(value:object,options:InspectOptions):boolean {
  if (options.showHidden || options.colors || options.sorted || custom in value) return false;
  if (Symbol.toStringTag in value || value instanceof Error || value instanceof RegExp ||
      value instanceof Date || value instanceof Number || value instanceof String ||
      value instanceof Boolean || ArrayBuffer.isView(value)) return false;
  const proto=Object.getPrototypeOf(value);
  const array=Array.isArray(value);
  if (array) {
    if (proto!==Array.prototype && proto!==null) {
      const ctor=proto && Object.getOwnPropertyDescriptor(proto,"constructor")?.value;
      if (typeof ctor!=="function" || ctor===Array) return false;
    }
    if (value.length > (options.maxArrayLength ?? 100)) return false;
  } else if (proto!==null) {
    if (proto===Object.prototype) return false;
    const ctor=Object.getOwnPropertyDescriptor(proto,"constructor")?.value;
    if (typeof ctor!=="function" || ctor===Object) return false;
  }
  let indexed=0;
  for (const key of Reflect.ownKeys(value)) {
    const d=Object.getOwnPropertyDescriptor(value,key);
    if (!d?.enumerable) continue;
    if (array && typeof key==="string" && /^(0|[1-9]\d*)$/.test(key) && Number(key)<value.length) {
      indexed++;
    } else if (array && typeof key==="string" && /^(0|[1-9]\d*)$/.test(key)) {
      return false;
    }
    if (!("value" in d)) return false;
    const item=d.value;
    if (item===value) return false;
    if (item && typeof item==="object") return false;
  }
  if (array && indexed===value.length && proto===Array.prototype) return false;
  return true;
}

// At depth zero, collapse non-empty children without invoking their getters.
function shallow(value:object,options:InspectOptions):string {
  const array=Array.isArray(value);
  const proto=Object.getPrototypeOf(value);
  const constructor=proto && Object.getOwnPropertyDescriptor(proto,"constructor")?.value;
  const name=typeof constructor==="function" ? constructor.name : "";
  const prefix=!proto ? "[Object: null prototype] " : name && name!=="Object" && name!=="Array" ?
    name+(array ? "("+value.length+")" : "")+" " : "";
  const fields:string[]=[];
  let index=0;
  const skip=(next:number)=>{
    const gap=next-index;
    if(gap>0) fields.push("<"+gap+" empty item"+(gap>1?"s":"")+">");
  };
  const opts={...options,depth:0,colors:false};
  let circular=false;
  function member(item:unknown) {
    if (item===value) {
      circular=true;
      return "[Circular *1]";
    }
    if (item instanceof Map || item instanceof Set) return display(item,{...opts,depth:-1},{options:opts});
    if (item && typeof item==="object" &&
        (objectKeys(item).length || Object.getOwnPropertySymbols(item).some(key=>Object.getOwnPropertyDescriptor(item,key)?.enumerable))) {
      return Array.isArray(item) ? "[Array]" : "[Object]";
    }
    return display(item,opts);
  }
  let trailing=false;
  for(const key of Reflect.ownKeys(value)){
    const d=Object.getOwnPropertyDescriptor(value,key);
    if(!d?.enumerable) continue;
    let label="";
    if(array && typeof key==="string" && /^(0|[1-9]\d*)$/.test(key) && Number(key)<value.length) {
      skip(Number(key));
      index=Number(key)+1;
    } else {
      if(array && !trailing){skip(value.length);trailing=true;}
      label=(typeof key==="symbol" ? String(key) : /^[a-zA-Z_$][\w$]*$/.test(key)?key:display(key,opts))+": ";
    }
    const item:unknown=d.value;
    const text=d.get ? (d.set?"[Getter/Setter]":"[Getter]") : d.set ? "[Setter]" : member(item);
    fields.push(label+text);
  }
  if(array && !trailing) skip(value.length);
  const start=(circular?"<ref *1> ":"")+prefix;
  if(!array && fields.join(", ").length+start.length+4>(options.breakLength??80))
    return start+"{\n  "+fields.join(",\n  ")+"\n}";
  return start+(array?"[":"{")+(fields.length?" "+fields.join(", ")+" ":"")+(array?"]":"}");
}

function ownsToString(value: object) {
  // Node checks the target directly. Never trust a proxy's virtual own
  // descriptor. Hosts without proxy detection may still deny the query.
  try { return !types.isProxy(value) && Object.hasOwn(value,"toString"); }
  catch { return false; }
}

function stringValue(value:unknown, options:InspectOptions) {
  if (typeof value==="number" || typeof value==="bigint") return numeric(value,options);
  if (value===null || typeof value!=="object" || Symbol.toPrimitive in value && !(value instanceof Date)) return String(value);
  const convert = value.toString;
  if (typeof convert==="function" && convert!==Object.prototype.toString &&
      convert!==Array.prototype.toString && convert!==Date.prototype.toString &&
      !ArrayBuffer.isView(value)) return String(value);
  // Node treats an own converter as explicit even if it reuses a built-in.
  if (typeof convert==="function" && ownsToString(value)) return String(value);
  if (value instanceof Map || value instanceof Set) {
    return display(value, {...options, depth:0, colors:false, compact:3});
  }
  if (Object.prototype.toString.call(value)==="[object Object]" || Array.isArray(value)) return shallow(value,options);
  return display(value,{...options,depth:0,colors:false,compact:3});
}

// Detect the host's own cycle diagnostic. Exceptions from a user toJSON
// method (including TypeError) must otherwise escape unchanged.
const jsonStringify = JSON.stringify;
const reflectApply = Reflect.apply;
const stringSplit: (this: unknown, separator: string, limit?: number) => string[] = String.prototype.split;
function firstErrorLine(error:unknown) {
  return reflectApply(stringSplit,(error as {message:unknown}).message,["\n",1])[0];
}
let cycleMessage: string | undefined;
function json(value:unknown) {
  try {return jsonStringify(value) ?? "undefined";}
  catch (e) {
    if (!cycleMessage) {
      try {
        const a: {a?:unknown} = {};
        a.a = a;
        jsonStringify(a);
      } catch (circularError) {
        cycleMessage = firstErrorLine(circularError);
      }
    }
    if ((e as {name:unknown}).name==="TypeError" && firstErrorLine(e)===cycleMessage) return "[Circular]";
    throw e;
  }
}
export function optionError(name:string, value:unknown) {
  const received = value==null ? String(value) : typeof value==="function" ?
    "function "+value.name : "type "+typeof value+" ("+display(value,{colors:false})+")";
  return Object.assign(new TypeError('The "' + name + '" ' + (name.includes(".") ? "property" : "argument")+
    " must be of type object. Received "+received), {code:"ERR_INVALID_ARG_TYPE"});
}
export function formatWithOptions(options:InspectOptions, ...args:unknown[]):string {
  if (!options || typeof options!=="object") throw optionError("inspectOptions",options);
  const first=args[0];
  let next=0;
  const parts:string[]=[];
  if (typeof first==="string") {
    next++;
    parts.push(first.replace(/%[%sdifjoOc]/g, token=>{
      if(token==="%%") return args.length>1?"%":token;
      if(next===args.length) return token;
      const value=args[next++];
      switch(token) {
        case "%s": return stringValue(value,options);
        case "%c": return "";
        case "%j": return json(value);
        case "%o": return display(value,{...options,depth:4,showHidden:true,showProxy:true});
        case "%O": return display(value,options);
        default:
          if (typeof value==="symbol") return "NaN";
          if (typeof value==="bigint" && token!=="%f") return numeric(value,options);
          return numeric(token==="%d" ? Number(value) : token==="%i" ?
            parseInt(String(value)) : parseFloat(String(value)), options);
      }
    }));
  }
  for(;next<args.length;next++){
    const value=args[next];
    parts.push(typeof value==="string"?value:display(value,options));
  }
  return parts.join(" ");
}
export function format(...args:unknown[]) {return formatWithOptions({},...args);}

export const inspectValue = Object.assign(function inspect(value:unknown,options?: InspectOptions|boolean,depth?:number,colors?:boolean) {
  if(typeof options==="boolean" || arguments.length>2) return legacyInspect(value,!!options,depth,colors);
  return display(value,{...defaultOptions,...options});
},legacyInspect,{defaultOptions,custom:Symbol.for("nodejs.util.inspect.custom")});
// The bundled util predates these primitive styles.
inspectValue.styles.bigint ??= "yellow";
inspectValue.styles.symbol ??= "green";
