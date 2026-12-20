// Spec: docs/specs/node-compat.md
import {inspect} from "node:util";

type Input = string | readonly string[];
type Entry = [0 | 1 | -1, string];
function validate(input:Input,name:string) {
  function check(value:unknown,field:string) {
    if(typeof value==="string") return;
    const received=value==null ? String(value) : typeof value==="object" && value.constructor?.name ?
      "an instance of "+value.constructor.name : typeof value==="function" ? "function "+value.name :
        "type "+typeof value+" ("+inspect(value)+")";
    throw Object.assign(new TypeError('The "'+field+'" argument must be of type string. Received '+received),
      {code:"ERR_INVALID_ARG_TYPE"});
  }
  if(!Array.isArray(input)) return check(input,name);
  for(let i=0;i<input.length;i++) check(input[i],name+"["+i+"]");
}

// Myers shortest edit path. Carry one midpoint per diagonal on the second
// walk, so recovering the edits does not need a quadratic trace of the grid.
function walk(a:Input,b:Input,left:number,top:number,right:number,bottom:number,split?:number) {
  const n=right-left,m=bottom-top;
  const offset=m+1;
  const xEnd=new Int32Array(m+n+3);
  const midX=split===undefined?undefined:new Int32Array(xEnd.length);
  const midY=split===undefined?undefined:new Int32Array(xEnd.length);
  for(let d=0;d<=n+m;d++) {
    for(let k=Math.max(-d,d-2*m);k<=Math.min(d,2*n-d);k+=2) {
      const i=offset+k;
      const down=k===-d || (k!==d && xEnd[i-1]!<xEnd[i+1]!);
      const prior=down?i+1:i-1;
      let x=xEnd[prior]!+(down?0:1);
      let y=x-k;
      while(x<n && y<m && a[left+x]===b[top+y]){x++;y++;}
      xEnd[i]=x;
      if(midX && midY) {
        midX[i]=d===split?x:midX[prior]!;
        midY[i]=d===split?y:midY[prior]!;
      }
      if(x>=n && y>=m) return {d,x:left+(midX?.[i]??0),y:top+(midY?.[i]??0)};
    }
  }
  throw new Error("No edit path");
}

export function diff(actual:Input,expected:Input):Entry[] {
  if(actual===expected) return [];
  validate(actual,"actual");
  validate(expected,"expected");
  if(!actual.length && !expected.length) throw new TypeError("Cannot convert undefined or null to object");
  const entries:Entry[]=[];
  function emit(left:number,top:number,right:number,bottom:number) {
    while(left<right && top<bottom && actual[left]===expected[top]) {
      entries.push([0,actual[left++]!]);top++;
    }
    if(left===right || top===bottom) {
      while(left<right) entries.push([1,actual[left++]!]);
      while(top<bottom) entries.push([-1,expected[top++]!]);
      return;
    }
    const n=right-left,m=bottom-top;
    let disjoint=false;
    if(n+m>512) {
      const tokens=new Set<string>();
      for(let i=left;i<right;i++) tokens.add(actual[i]!);
      disjoint=true;
      for(let i=top;i<bottom;i++) if(tokens.has(expected[i]!)){disjoint=false;break;}
    }
    const distance=disjoint?n+m:walk(actual,expected,left,top,right,bottom).d;
    if(distance===n+m) {
      while(left<right) entries.push([1,actual[left++]!]);
      while(top<bottom) entries.push([-1,expected[top++]!]);
    } else if(distance===1) {
      if(n>m) entries.push([1,actual[left++]!]);
      else entries.push([-1,expected[top++]!]);
      emit(left,top,right,bottom);
    } else {
      const {x,y}=walk(actual,expected,left,top,right,bottom,Math.floor(distance/2));
      emit(left,top,x,y);
      emit(x,y,right,bottom);
    }
  }
  emit(0,0,actual.length,expected.length);
  return entries;
}
