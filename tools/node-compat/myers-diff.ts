// Spec: docs/specs/node-compat.md
type Input = string | readonly string[];
type Entry = [0 | 1 | -1, string];

// Myers shortest edit path. Carry one midpoint per diagonal on the second
// walk, so recovering the edits does not need a quadratic trace of the grid.
function walk(left:number,top:number,right:number,bottom:number,equal:(x:number,y:number)=>boolean,split?:number) {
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
      while(x<n && y<m && equal(left+x,top+y)){x++;y++;}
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

export function diffEntries(actual:Input,expected:Input,checkCommaDisparity=false):Entry[] | undefined {
  const actualLength=actual.length, expectedLength=expected.length;
  const size=actualLength+expectedLength;
  if(size===0) return undefined;
  if(size>=2**31) throw Object.assign(new RangeError('The value of "myersDiff input size" is out of range. It must be < 2^31. Received '+size),{code:"ERR_OUT_OF_RANGE"});
  const entries:Entry[]=[];
  function eq(x:number,y:number) {
    const av=actual[x],bv=expected[y];
    if(av===bv) return true;
    if(checkCommaDisparity) return av+","===bv || av===bv+",";
    return false;
  }
  function emit(left:number,top:number,right:number,bottom:number) {
    while(left<right && top<bottom && eq(left,top)) {
      const line=actual[left++]!;
      entries.push([0,checkCommaDisparity && !line.endsWith(",") ? expected[top]! : line]);
      top++;
    }
    if(left===right || top===bottom) {
      while(left<right) entries.push([1,actual[left++]!]);
      while(top<bottom) entries.push([-1,expected[top++]!]);
      return;
    }
    const n=right-left,m=bottom-top;
    let disjoint=false;
    if(!checkCommaDisparity && n+m>512) {
      const tokens=new Set<string>();
      for(let i=left;i<right;i++) tokens.add(actual[i]!);
      disjoint=true;
      for(let i=top;i<bottom;i++) if(tokens.has(expected[i]!)){disjoint=false;break;}
    }
    const distance=disjoint?n+m:walk(left,top,right,bottom,eq).d;
    if(distance===n+m) {
      while(left<right) entries.push([1,actual[left++]!]);
      while(top<bottom) entries.push([-1,expected[top++]!]);
    } else if(distance===1) {
      if(n>m) entries.push([1,actual[left++]!]);
      else entries.push([-1,expected[top++]!]);
      emit(left,top,right,bottom);
    } else {
      const {x,y}=walk(left,top,right,bottom,eq,Math.floor(distance/2));
      emit(left,top,x,y);
      emit(x,y,right,bottom);
    }
  }
  emit(0,0,actualLength,expectedLength);
  return entries;
}

// The internal API lists edits in backtracking order. The public API uses
// the forward order directly, without reversing the list twice.
export function myersDiff(actual:Input,expected:Input,checkCommaDisparity=false) {
  return diffEntries(actual,expected,checkCommaDisparity)?.reverse();
}
