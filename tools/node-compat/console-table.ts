// Spec: docs/specs/node-compat.md
import {types, type InspectOptions} from "node:util";
import {columns as width} from "./readline-display";
import {display,inspectValue} from "./util-format";

function render(headers:string[],rows:string[][]) {
  const sizes=headers.map(width);
  for(const row of rows) row.forEach((value,i)=>{sizes[i]=Math.max(sizes[i]??0,width(value));});
  const line=(left:string,middle:string,right:string)=>left+sizes.map(n=>"─".repeat(n+2)).join(middle)+right;
  const row=(values:string[])=>"│ "+values.map((value,i)=>value+" ".repeat((sizes[i]??0)-width(value))).join(" │ ")+" │";
  return [line("┌","┬","┐"),row(headers),line("├","┼","┤"),...rows.map(row),line("└","┴","┘")].join("\n");
}
// Capture the existing classifier before util-types removes it at bootstrap.
const classify=(globalThis as {__cavettoBuiltinClass?:(value:object)=>number}).__cavettoBuiltinClass;
const typedPrototype=Object.getPrototypeOf(Uint8Array.prototype);
const typedLength=Object.getOwnPropertyDescriptor(typedPrototype,"length")?.get;
const typedTag=Object.getOwnPropertyDescriptor(typedPrototype,Symbol.toStringTag)?.get;

function fitsLine(fields:string[],open:string,{compact=3,breakLength=Infinity,colors}:InspectOptions) {
  if(compact!==true && !(typeof compact==="number" && compact>=1)) return false;
  if(breakLength===Infinity) return fields.every(field=>!field.includes("\n"));
  // At depth zero Node reserves the opening bracket, spaces and ten extra
  // characters for numeric compact modes. True reserves one separator per field.
  let size=fields.length+(compact===true ? 0 : fields.length+open.length+10);
  if(size+fields.length>breakLength) return false;
  for(const field of fields) {
    size+=colors ? field.replace(/\x1b\[\d\d?m/g,"").length : field.length;
    if(size>breakLength || (compact!==true && field.includes("\n"))) return false;
  }
  return true;
}

function arrayText(items:unknown[],length:number,options:InspectOptions,open="[") {
  if(!length && !options.showHidden) return open+"]";
  const fields=items.map(item=>display(item,options));
  const more=length-items.length;
  if(more>0) fields.push("... "+more+" more item"+(more===1 ? "" : "s"));
  if(options.showHidden) fields.push("[length]: "+display(length,options));
  if(fitsLine(fields,open,options)) return open+" "+fields.join(", ")+" ]";
  if(options.compact===true) return open+(open==="[" ? " " : "\n  ")+fields.join(",\n  ")+" ]";
  return open+"\n  "+fields.join(",\n  ")+"\n]";
}
function inspectCell(value:unknown, readOptions: () => InspectOptions) {
  const typed=types.isTypedArray(value);
  const keys=!typed && value && typeof value==="object" ? Object.keys(value) : [];
  const depth=!Array.isArray(value) && keys.length>2 ? -1 : 0;
  const overrides=readOptions();
  const options={depth,breakLength:Infinity,maxArrayLength:3,...overrides};
  if(!typed && !Array.isArray(value)) return display(value,options);
  const limit=options.maxArrayLength===null ? Infinity : Math.max(0,options.maxArrayLength ?? 3);
  if(typed) {
    // Keep Buffer's hex inspector and custom hooks. Preview plain views by
    // index without invoking a user iterator or a species constructor.
    const proto=Object.getPrototypeOf(value);
    const buffer=proto===Buffer.prototype;
    if(!typedLength || !typedTag ||
        (options.customInspect!==false && (Symbol.for("nodejs.util.inspect.custom") in value || "inspect" in value)) ||
        (!buffer && (!proto || Object.getPrototypeOf(proto)!==typedPrototype))) return display(value,options);
    const length:number=typedLength.call(value);
    // A plain view has one enumerable key per element. Node reduces depth for
    // more than two keys but returns an empty visible view before that check.
    const brief=!buffer && (length>0 || options.showHidden) &&
      (Object.hasOwn(overrides,"depth") ? (options.depth ?? 0)<0 : length>2);
    if(!brief && (options.showHidden || (options.depth ?? 0)<0)) return display(value,options);
    // node_builtin_class returns 15 only for direct typed arrays without
    // named or symbol properties. A summary never needs the list of indices.
    if(classify) {
      if(classify(value)!==15) return display(value,options);
    } else if(brief) {
      if(Object.hasOwn(value,"constructor") || Object.hasOwn(value,Symbol.toStringTag)) return display(value,options);
    } else if(Reflect.ownKeys(value).length!==length) return display(value,options);
    const tag=typedTag.call(value);
    if(brief) {
      const label="["+tag+"]";
      const style=options.colors && inspectValue.styles.special;
      const color=typeof style==="string" && inspectValue.colors[style];
      return color ? "\x1b["+color[0]+"m"+label+"\x1b["+color[1]+"m" : label;
    }
    const title=buffer ? "Buffer("+length+") ["+tag+"]" : tag+"("+length+")";
    const items:unknown[]=[];
    for(let i=0;i<Math.min(length,limit);i++) items.push(value[i]);
    return arrayText(items,length,options,title+" [");
  }
  const preview=():unknown[]|undefined=>{
    try {
      if((options.depth ?? 0)<0 || Object.getOwnPropertySymbols(value).length ||
          Object.getPrototypeOf(value)!==Array.prototype ||
          Symbol.for("nodejs.util.inspect.custom") in value || "inspect" in value ||
          keys.length!==value.length || Object.getOwnPropertyNames(value).length!==keys.length+1) return;
      const items:unknown[]=[];
      for(let i=0;i<keys.length;i++) {
        const d=Object.getOwnPropertyDescriptor(value,i);
        if(keys[i]!==String(i) || !d || !Object.hasOwn(d,"value") ||
            (d.value!==null && typeof d.value==="object") || typeof d.value==="function") return;
        if(i<limit) items.push(d.value);
      }
      return items;
    } catch {
      return;
    }
  };
  const items=preview();
  return items ? arrayText(items,keys.length,options) : display(value,options);
}
function record(value:unknown):value is Record<string,unknown> {
  return value!==null && (typeof value==="object" || typeof value==="function");
}

export function tableText(data:unknown,properties?:string[], readOptions: () => InspectOptions = () => ({})): unknown {
  if(properties!==undefined && !Array.isArray(properties)) {
    throw Object.assign(new TypeError('The "properties" argument must be an instance of Array'),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if(!record(data) || typeof data==="function") return data;
  const cell=(value:unknown)=>inspectCell(value,readOptions);
  // Node formats numeric collection indices after inspecting all the entries.
  const collection=(headers: string[], rows: string[][]) =>
    render(["(iteration index)",...headers],rows.map((row,i)=>[cell(i),...row]));
  if(types.isMap(data)) {
    const rows: string[][] = [];
    // A custom Map iterator may yield indexed pairs with their own iterator.
    for(const {0: key, 1: value} of data) {
      rows.push([cell(key),cell(value)]);
    }
    return collection(["Key","Values"],rows);
  }
  if(types.isSet(data)) {
    const rows: string[][] = [];
    // Inspection can change the set or throw before the next value is read.
    for(const value of data) rows.push([cell(value)]);
    return collection(["Values"],rows);
  }
  const mapCursor=types.isMapIterator(data);
  if(mapCursor || types.isSetIterator(data)) {
    // SpiderMonkey has no non-consuming iterator preview API.
    const values=Array.from(data as unknown as Iterable<unknown>);
    if(mapCursor && values.length && values.every((v):v is [unknown,unknown]=>Array.isArray(v) && v.length===2)) {
      return collection(["Key","Values"],values.map(({0: k, 1: v})=>[cell(k),cell(v)]));
    }
    return collection(["Values"],values.map(v=>[cell(v)]));
  }
  const columns: Record<string,boolean>=Object.create(null);
  let addValues=false;
  const rows=Object.keys(data).map(name=>{
    const v=data[name];
    const item=record(v) ? v : undefined;
    const fields: Record<string,string>=Object.create(null);
    let keys=properties;
    if(keys===undefined) {
      if(item===undefined) {
        addValues=true;
        return {name,fields,value:cell(v)};
      }
      keys=Object.keys(item);
    }
    for(const key of keys) {
      columns[key]=true;
      fields[key]=item!==undefined && Object.hasOwn(item,key) ? cell(item[key]) : "";
    }
    return {name,fields,value:""};
  });
  const keys=Object.keys(columns);
  const headers=["(index)",...keys];
  if(addValues) headers.push("Values");
  return render(headers,rows.map(({name,fields,value})=>{
    const row=[name,...keys.map(key=>fields[key] ?? "")];
    if(addValues) row.push(value);
    return row;
  }));
}
