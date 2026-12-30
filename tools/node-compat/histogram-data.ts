// Spec: docs/specs/node-compat.md
// Sparse HDR layout. Keep the populated cells in the realm, so an empty
// high-precision histogram has constant space and no external lifetime.
declare const __CAVETTO_WEB__: boolean;
declare const __CAVETTO_CHILD__: boolean;
const native: typeof import("./bridge.cjs") | undefined = __CAVETTO_WEB__ || __CAVETTO_CHILD__ ? undefined : require("./bridge.cjs");
export function histogramHost() {
  if (!native) throw Object.assign(new Error("Histogram operation is not supported"),{code:"ENOTSUP"});
  return native;
}

export type Options = {
  lowest?: number|bigint; highest?: number|bigint; figures?: number;
  halfLife?: number; threshold?: number;
};
export const maxInt = (1n<<63n)-1n;
export function fail(code:string, name:string):never {
  const Kind = code==="ERR_OUT_OF_RANGE" ? RangeError : TypeError;
  throw Object.assign(new Kind("Invalid "+name),{code});
}
export function object(o:unknown) {
  if (!o || typeof o!=="object" || Array.isArray(o)) fail("ERR_INVALID_ARG_TYPE","options");
}
export function numeric(n:unknown, name:string):asserts n is number {
  if (typeof n!=="number") fail("ERR_INVALID_ARG_TYPE",name);
}
export function integer(n:unknown, name:string, limit=Number.MAX_SAFE_INTEGER):asserts n is number {
  numeric(n,name);
  if (!Number.isSafeInteger(n) || n<1 || n>limit) fail("ERR_OUT_OF_RANGE",name);
}
export function positive(n:number|bigint, name="val") {
  if (typeof n!=="bigint") integer(n,name);
  if (n<1 || n>maxInt) fail("ERR_OUT_OF_RANGE",name);
  return BigInt(n);
}
function log2(n:bigint) {
  return n<=0xffffffffn ? 31-Math.clz32(Number(n)) : 63-Math.clz32(Number(n>>32n));
}
type Bucket = {index:number; low:bigint; width:bigint; mid:number; count:bigint; end:bigint};
export class Data {
  readonly lowest:bigint;
  readonly highest:bigint;
  readonly figures:number;
  readonly half:number;
  readonly unit:number;
  readonly length:number;
  alpha=0;
  threshold=0n;
  average=0;
  variance=0;
  rate=0;
  offset=0;
  ratio=1;
  count=0n;
  exceeds=0n;
  min=maxInt;
  max=0n;
  resetCount=0;
  lastTime:bigint|undefined;
  cells=new Map<number,bigint>();
  #sorted:Bucket[]|undefined;
  constructor(options:Options={}) {
    object(options);
    const {lowest=1,highest=Number.MAX_SAFE_INTEGER,figures=3,halfLife=0,threshold=0}=options;
    this.lowest=positive(lowest,"lowest");
    this.highest=positive(highest,"highest");
    if (this.highest<2n*this.lowest) fail("ERR_OUT_OF_RANGE","highest");
    integer(figures,"figures",5);
    this.figures=figures;
    numeric(halfLife,"halfLife");
    numeric(threshold,"threshold");
    if (halfLife<0 || threshold<0 || !Number.isFinite(threshold)) fail("ERR_OUT_OF_RANGE","EWMA");
    this.threshold=BigInt(Math.trunc(threshold));
    this.alpha=halfLife>0 ? 1-2**(-1/halfLife) : 0;
    this.unit=log2(this.lowest);
    this.half=2**Math.ceil(Math.log2(10**figures));
    this.length=this.half*(2+Math.max(0,log2(this.highest)-this.unit-Math.log2(this.half)));
  }
  index(value:bigint) {
    const shift=Math.max(0,log2(value)-this.unit-Math.log2(this.half));
    return shift*this.half+Number(value>>BigInt(this.unit+shift));
  }
  range(index:number) {
    const shift=Math.max(0,Math.floor(index/this.half)-1);
    const width=1n<<BigInt(this.unit+shift);
    const low=BigInt(index-shift*this.half)*width;
    return {low,width};
  }
  buckets() {
    if (!this.#sorted) {
      let end=0n;
      this.#sorted=[...this.cells].sort(([a],[b])=>a-b).map(([index,count])=>{
        const {low,width}=this.range(index);
        end+=count;
        return {index,low,width,mid:Number(low+(width>>1n)),count,end};
      });
    }
    return this.#sorted;
  }
  blank() { return new Data({lowest:this.lowest,highest:this.highest,figures:this.figures}); }
  copy() {
    const result=this.blank();
    Object.assign(result,this,{cells:new Map(this.cells)});
    return result;
  }
  reset() {
    this.cells.clear();
    this.#sorted=undefined;
    this.count=this.exceeds=this.max=0n;
    this.min=maxInt;
    this.average=this.variance=this.rate=0;
    this.lastTime=undefined;
    this.resetCount++;
  }
  put(index:number, n:bigint) {
    if (this.count+n>maxInt) fail("ERR_OUT_OF_RANGE","count");
    const next=(this.cells.get(index)??0n)+n;
    if (next>0n) this.cells.set(index,next);
    else this.cells.delete(index);
    this.count+=n;
    this.#sorted=undefined;
  }
  record(v:bigint, n=1n) {
    if (v>this.highest) { this.exceeds+=n; return; }
    const first=this.count===0n;
    this.put(this.index(v),n);
    if (this.alpha>0) {
      const error=v>this.threshold && this.threshold>0n ? 1 : 0;
      if (first) { this.average=Number(v); this.rate=error; }
      else {
        const delta=Number(v)-this.average;
        this.average+=this.alpha*delta;
        this.variance=(1-this.alpha)*(this.variance+this.alpha*delta*delta);
        this.rate+=this.alpha*(error-this.rate);
      }
    }
    if (this.min>v) this.min=v;
    if (this.max<v) this.max=v;
  }
  bounds() {
    const cells=this.buckets();
    this.min=cells[0]?.low??maxInt;
    const last=cells.at(-1);
    this.max=last ? last.low+last.width-1n : 0n;
  }
  compatible(other:Data) {
    return this.lowest===other.lowest && this.highest===other.highest &&
      this.figures===other.figures && this.offset===other.offset;
  }
  merge(other:Data, subtract=false, strict=false) {
    const same=this.compatible(other);
    if (strict && !same) fail("ERR_INVALID_ARG_VALUE","histogram layout");
    if (strict && this.resetCount!==other.resetCount) fail("ERR_INVALID_STATE","reset count");
    if (strict && this.exceeds<other.exceeds) fail("ERR_INVALID_ARG_VALUE","earlier histogram");
    for (const {index,low,count} of other.buckets()) {
      const target=same ? index : this.index(low);
      if (target>=this.length) continue;
      const present=this.cells.get(target)??0n;
      if (strict && present<count) fail("ERR_INVALID_ARG_VALUE","earlier histogram");
      this.put(target,subtract ? -(count<present ? count : present) : count);
    }
    if (subtract) {
      this.exceeds=this.exceeds>other.exceeds ? this.exceeds-other.exceeds : 0n;
      this.resetCount++;
      this.bounds();
    } else {
      this.exceeds+=other.exceeds;
      if (same) {
        if (other.min<this.min) this.min=other.min;
        if (other.max>this.max) this.max=other.max;
      } else this.bounds();
    }
  }
  quantile(p:number) {
    if (this.count===0n) return 0n;
    const rank=p===100 ? this.count : BigInt(Math.max(1,Math.round(Number(this.count)*(p/100))));
    const bucket=this.buckets().find(b=>b.end>=rank)??this.buckets().at(-1)!;
    return bucket.low+bucket.width-1n;
  }
  moments() {
    const n=Number(this.count);
    const cells=this.buckets();
    const mean=cells.reduce((s,b)=>s+b.mid*Number(b.count),0)/n;
    let square=0,cube=0,fourth=0;
    for (const b of cells) {
      const d=b.mid-mean, term=d*d*Number(b.count);
      square+=term;
      cube+=term*d;
      fourth+=term*d*d;
    }
    const stddev=Math.sqrt(square/n);
    return {mean,stddev,skewness:n<3 || !stddev ? 0 : cube/n/stddev**3,
      kurtosis:n<4 || !stddev ? 0 : fourth/n/stddev**4-3};
  }
  // Wire layout shared with node_histogram.rs. All counts remain integers.
  export():Uint8Array {
    const {taskSync}=histogramHost();
    const cells=this.buckets();
    const data=new BigUint64Array(15+2*cells.length);
    const floats=new Float64Array(data.buffer);
    data.set([1n,this.lowest,this.highest,BigInt(this.figures),this.count,this.min,this.max,
      BigInt(this.offset),0n,BigInt(this.length)]);
    floats[8]=this.ratio;
    floats.set([this.alpha,this.average,this.variance,this.rate],10);
    data[14]=this.threshold;
    let cursor=15;
    for (const {index,count} of cells) {
      data[cursor++]=BigInt((index+this.length-this.offset)%this.length);
      data[cursor++]=count;
    }
    if (this.offset) {
      const physical=cells.map(b=>[(b.index+this.length-this.offset)%this.length,b.count] as const)
        .sort(([a],[b])=>a-b);
      for (let i=0;i<physical.length;i++) data.set([BigInt(physical[i]![0]),physical[i]![1]],15+2*i);
    }
    return taskSync("histogram.export",[],new Uint8Array(data.buffer));
  }
}
export function decode(bytes:Uint8Array) {
  if (!(bytes instanceof Uint8Array)) fail("ERR_INVALID_ARG_TYPE","data");
  const {taskSync}=histogramHost();
  const raw:Uint8Array=taskSync("histogram.import",[],bytes);
  const data=new BigUint64Array(raw.buffer,raw.byteOffset,raw.byteLength/8);
  const floats=new Float64Array(raw.buffer,raw.byteOffset,data.length);
  const state=new Data({lowest:data[1]!,highest:data[2]!,figures:Number(data[3])});
  state.offset=Number(data[7]);
  state.ratio=floats[8]!;
  state.alpha=floats[10]!;
  state.average=floats[11]!;
  state.variance=floats[12]!;
  state.rate=floats[13]!;
  state.threshold=data[14]!;
  for (let i=15;i<data.length;i+=2) {
    state.put((Number(data[i])+state.offset)%state.length,data[i+1]!);
  }
  state.bounds();
  if (data[5]!<=maxInt) state.min=data[5]!;
  if (data[6]!<=maxInt) state.max=data[6]!;
  return state;
}
