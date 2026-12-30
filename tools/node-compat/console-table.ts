// Spec: docs/specs/node-compat.md
import {types} from "node:util";
import {display} from "./util-format";

function width(text:string) {
  let cells=0;
  for(const ch of text.normalize("NFC")) {
    if (/[\p{Mark}\p{Cc}\p{Cf}]/u.test(ch)) continue;
    cells+=/[\u1100-\u115f\u2329\u232a\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe10-\ufe19\ufe30-\ufe6f\uff01-\uff60\uffe0-\uffe6\u{20000}-\u{3fffd}\p{Emoji_Presentation}]/u.test(ch) ? 2 : 1;
  }
  return cells;
}
function render(headers:string[],rows:string[][]) {
  const sizes=headers.map(width);
  for(const row of rows) row.forEach((value,i)=>{sizes[i]=Math.max(sizes[i]??0,width(value));});
  const line=(left:string,middle:string,right:string)=>left+sizes.map(n=>"─".repeat(n+2)).join(middle)+right;
  const row=(values:string[])=>"│ "+values.map((value,i)=>value+" ".repeat((sizes[i]??0)-width(value))).join(" │ ")+" │";
  return [line("┌","┬","┐"),row(headers),line("├","┼","┤"),...rows.map(row),line("└","┴","┘")].join("\n");
}
function cell(value:unknown) {
  const keys=value && typeof value==="object" ? Object.keys(value) : [];
  const depth=!Array.isArray(value) && keys.length>2 ? -1 : 0;
  const options={depth,colors:false,compact:true as const,breakLength:Infinity,maxArrayLength:3};
  const preview=():unknown[]|undefined=>{
    try {
      if(!Array.isArray(value) || Object.getOwnPropertySymbols(value).length ||
          Object.getPrototypeOf(value)!==Array.prototype ||
          Symbol.for("nodejs.util.inspect.custom") in value || "inspect" in value ||
          keys.length!==value.length || Object.getOwnPropertyNames(value).length!==keys.length+1) return;
      const items:unknown[]=[];
      for(let i=0;i<keys.length;i++) {
        const d=Object.getOwnPropertyDescriptor(value,i);
        if(keys[i]!==String(i) || !d || !Object.hasOwn(d,"value") ||
            (d.value!==null && typeof d.value==="object") || typeof d.value==="function") return;
        if(i<3) items.push(d.value);
      }
      return items;
    } catch {
      return;
    }
  };
  const items=preview();
  if(!items) return display(value,options);
  if(!items.length) return "[]";
  const fields=items.map(item=>display(item,options));
  const more=keys.length-3;
  if(more>0) fields.push("... "+more+" more item"+(more===1 ? "" : "s"));
  return "[ "+fields.join(", ")+" ]";
}
function record(value:unknown):value is Record<string,unknown> {
  return value!==null && (typeof value==="object" || typeof value==="function");
}
export function tableText(data:unknown,properties?:string[]) {
  if(properties!==undefined && !Array.isArray(properties)) {
    throw Object.assign(new TypeError('The "properties" argument must be an instance of Array'),{code:"ERR_INVALID_ARG_TYPE"});
  }
  if(!record(data) || typeof data==="function") return data;
  const iteration="(iteration index)";
  if(types.isMap(data)) {
    const rows: string[][] = [];
    // A custom Map iterator may yield indexed pairs with their own iterator.
    for(const {0: key, 1: value} of data) {
      rows.push([String(rows.length),cell(key),cell(value)]);
    }
    return render([iteration,"Key","Values"],rows);
  }
  if(types.isSet(data)) {
    const rows: string[][] = [];
    // Inspection can change the set or throw before the next value is read.
    for(const value of data) rows.push([String(rows.length),cell(value)]);
    return render([iteration,"Values"],rows);
  }
  const mapCursor=types.isMapIterator(data);
  if(mapCursor || types.isSetIterator(data)) {
    // SpiderMonkey has no non-consuming iterator preview API.
    const values=Array.from(data as unknown as Iterable<unknown>);
    if(mapCursor && values.length && values.every((v):v is [unknown,unknown]=>Array.isArray(v) && v.length===2)) {
      return render([iteration,"Key","Values"],values.map(({0: k, 1: v},i)=>[String(i),cell(k),cell(v)]));
    }
    return render([iteration,"Values"],values.map((v,i)=>[String(i),cell(v)]));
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
