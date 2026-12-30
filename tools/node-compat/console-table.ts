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

function groupedRows(fields:string[],numeric:boolean,options:InspectOptions) {
  const {compact=3,breakLength=Infinity,maxArrayLength}=options;
  if(typeof compact!=="number" || compact<1) return;
  // Keep the truncation notice out of the column measurements.
  const count=fields.length-Number((maxArrayLength ?? Infinity)<fields.length);
  const widths:number[]=[];
  let widest=0,total=0;
  for(let i=0;i<count;i++) {
    const size=width(fields[i]!);
    widths.push(size);
    widest=Math.max(widest,size+2);
    total+=size+2;
  }
  // Node's inspect groups short, similarly sized entries into roughly square
  // blocks when at least three columns fit. Each column includes ", ".
  if(widest*3>=breakLength || (widest>8 && total<=5*widest)) return;
  const bias=Math.max(widest-3-Math.sqrt(widest-total/fields.length),1);
  const columns=Math.min(Math.round(Math.sqrt(2.5*bias*count)/bias),Math.floor(breakLength/widest),
    Math.floor(compact*4),15);
  if(!(columns>1)) return;
  const sizes=new Array<number>(columns).fill(0);
  widths.forEach((size,i)=>{sizes[i%columns]=Math.max(sizes[i%columns]!,size);});
  const rows:string[]=[];
  let row="";
  for(let i=0;i<count;i++) {
    const padding=" ".repeat(sizes[i%columns]!-widths[i]!);
    row+=(numeric ? padding : "")+fields[i]!;
    if((i+1)%columns===0 || i+1===count) {
      rows.push(row);
      row="";
    } else row+=", "+(numeric ? "" : padding);
  }
  if(count<fields.length) rows.push(fields[count]!);
  return rows;
}

function arrayText(items:unknown[],length:number,options:InspectOptions,open:string,numeric=true) {
  if(!length && !options.showHidden) return open+"]";
  const fields=items.map(item=>display(item,options));
  const more=length-items.length;
  if(more>0) fields.push("... "+more+" more item"+(more===1 ? "" : "s"));
  if(options.showHidden) fields.push("[length]: "+display(length,options));
  const rows=fields.length>6 ? groupedRows(fields,numeric,options) : undefined;
  if(!rows && fitsLine(fields,open,options)) return open+" "+fields.join(", ")+" ]";
  if(options.compact===true) return open+(open==="[" ? " " : "\n  ")+fields.join(",\n  ")+" ]";
  return open+"\n  "+(rows ?? fields).join(",\n  ")+"\n]";
}
function inspectCell(value:unknown, readOptions: () => InspectOptions) {
  const typed=types.isTypedArray(value);
  const length:number=typed && typedLength ? typedLength.call(value) : 0;
  // Every index is enumerable. Only a short view with extra properties can
  // need a key count to choose the default depth passed to inspect hooks.
  const plain=typed && classify?.(value)===15;
  const countKeys=!typed || (length<=2 && classify && !plain);
  const keys=countKeys && value && typeof value==="object" ? Object.keys(value) : [];
  const depth=!Array.isArray(value) && (length>2 || keys.length>2) ? -1 : 0;
  const options={depth,breakLength:Infinity,maxArrayLength:3,...readOptions()};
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
    // Node returns an empty visible view before checking depth.
    const brief=(options.depth ?? 0)<0 && (length>0 || options.showHidden);
    if(!brief && options.showHidden) return display(value,options);
    // node_builtin_class returns 15 only for direct typed arrays without
    // named or symbol properties. A summary never needs the list of indices.
    if(classify) {
      if(!plain) return display(value,options);
    } else if(brief) {
      if(Object.hasOwn(value,"constructor") || Object.hasOwn(value,Symbol.toStringTag)) return display(value,options);
    } else if(Reflect.ownKeys(value).length!==length) return display(value,options);
    const tag=typedTag.call(value);
    if(brief) {
      const label=buffer ? "[Buffer ["+tag+"]]" : "["+tag+"]";
      const style=options.colors && inspectValue.styles.special;
      const color=typeof style==="string" && inspectValue.colors[style];
      return color ? "\x1b["+color[0]+"m"+label+"\x1b["+color[1]+"m" : label;
    }
    const title=buffer ? "Buffer("+length+") ["+tag+"]" : tag+"("+length+")";
    const items:unknown[]=[];
    for(let i=0;i<Math.min(length,limit);i++) items.push(value[i]);
    return arrayText(items,length,options,title+" [");
  }
  const preview=()=>{
    try {
      if((options.depth ?? 0)<0 || Object.getOwnPropertySymbols(value).length ||
          Object.getPrototypeOf(value)!==Array.prototype ||
          Symbol.for("nodejs.util.inspect.custom") in value || "inspect" in value ||
          keys.length!==value.length || Object.getOwnPropertyNames(value).length!==keys.length+1) return;
      const items:unknown[]=[];
      // Node decides alignment from the source slots corresponding to the
      // output fields, including the slot occupied by a truncation notice.
      const count=Math.min(keys.length,limit)+Number(keys.length>limit)+Number(!!options.showHidden);
      let numeric=count>6 && count<=keys.length;
      for(let i=0;i<keys.length;i++) {
        const d=Object.getOwnPropertyDescriptor(value,i);
        if(keys[i]!==String(i) || !d || !Object.hasOwn(d,"value") ||
            (d.value!==null && typeof d.value==="object") || typeof d.value==="function") return;
        if(numeric && i<count && typeof d.value!=="number" && typeof d.value!=="bigint") numeric=false;
        if(i<limit) items.push(d.value);
      }
      return {items,numeric};
    } catch {
      return;
    }
  };
  const data=preview();
  return data ? arrayText(data.items,keys.length,options,"[",data.numeric) : display(value,options);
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
