// Spec: docs/specs/node-compat.md
import {Data,decode,fail,integer,maxInt,numeric,object,positive,type Options} from "./histogram-data.ts";
import {markAsUncloneable,markAsUntransferable} from "./clone-policy.ts";
import {histogramHost} from "./histogram-data.ts";

declare const __CAVETTO_WEB__: boolean;
declare const __CAVETTO_CHILD__: boolean;
import {received} from "./argument-errors.ts";
import {inspect} from "node:util";

const key=Symbol("histogram");
const states=new WeakMap<object,{data:Data,recordable:boolean}>();
const read=states.get.bind(states), store=states.set.bind(states);
function state(h:unknown, other=false) {
  const slot=read(h as object);
  if (!slot) fail(other ? "ERR_INVALID_ARG_TYPE" : "ERR_INVALID_THIS","Histogram");
  return slot.data;
}
function recordable(h:unknown,other=false) {
  const slot=read(h as object);
  if (!slot?.recordable) fail(other ? "ERR_INVALID_ARG_TYPE" : "ERR_INVALID_THIS","RecordableHistogram");
  return slot.data;
}
function percent(p:number) {
  numeric(p,"percentile");
  if (!(p>0 && p<=100)) fail("ERR_OUT_OF_RANGE","percentile");
  return p;
}
function percentiles(d:Data) {
  const result=new Map<number,bigint>();
  let p=0;
  for (const cell of d.buckets()) {
    const rank=100*Number(cell.end)/Number(d.count);
    while (p<=rank && p<100) {
      result.set(p,cell.low);
      if (cell.end===d.count) break;
      const next=(100+p)/2;
      if (next===p) break;
      p=next;
    }
  }
  result.set(100,d.buckets().at(-1)?.low??0n);
  return result;
}
function group(d:Data,first:number,base?:number) {
  integer(first,"bucket");
  if (base!==undefined) {
    numeric(base,"base");
    if (!(base>1)) fail("ERR_OUT_OF_RANGE","base");
  }
  const output=new Map<number,number>();
  let edge=first, sum=0;
  for (const b of d.buckets()) {
    while (edge<Number(b.low)) {
      if (output.size>=1_000_000) fail("ERR_OUT_OF_RANGE","bucket count");
      output.set(edge,sum);
      sum=0;
      edge=base===undefined ? edge+first : Math.max(edge+1,Math.trunc(edge*base));
    }
    sum+=Number(b.count);
  }
  if (d.count) output.set(edge,sum);
  return output;
}
function confidence(options:{confidence?:number}) {
  object(options);
  const {confidence=0.95}=options;
  numeric(confidence,"confidence");
  if (!(confidence>0 && confidence<1)) fail("ERR_OUT_OF_RANGE","confidence");
  return confidence;
}
function stats(c:number, x=0, df?:number):[number,number] {
  const {taskSync}=histogramHost();
  return taskSync("histogram.stats",[String(c),x,df]);
}
function dict<T extends object>(data:T):T { return Object.assign(Object.create(null),data); }

// Rank tests use the weighted union of both lists, never an expanded sample.
function compare(a:Data,b:Data) {
  let ks=0, u=0, ties=0;
  const n=Number(a.count), m=Number(b.count);
  if (!n || !m) return {ks,u,ties};
  const counts=new Map<number,[number,number]>();
  for (const [index,data] of [a,b].entries()) {
    for (const cell of data.buckets()) {
      const pair=counts.get(cell.mid)??[0,0];
      pair[index]=Number(cell.count);
      counts.set(cell.mid,pair);
    }
  }
  let left=0,right=0;
  for (const [, [x,y]] of [...counts].sort(([x],[y])=>x-y)) {
    u+=x*(right+y/2);
    ties+=(x+y)**3-(x+y);
    left+=x;
    right+=y;
    ks=Math.max(ks,Math.abs(left/n-right/m));
  }
  return {ks,u,ties};
}

type DensityOptions = {bins?:number; probabilities?:number[]; dequantize?:"hdr"|"all"|"none"; cache?:boolean};
type Estimate = {quantiles:number[];corrections:number};
const cached=new WeakMap<ReturnType<Data["buckets"]>,Uint8Array>();
function distribution(data:Data,options:DensityOptions) {
  object(options);
  const {bins,probabilities:input,dequantize="hdr",cache=false}=options;
  const probabilities:number[]=[];
  if (input===undefined) {
    const size=bins===undefined ? 100 : bins;
    integer(size,"bins",1000);
    for (let i=0;i<=size;i++) probabilities.push(i/size);
  } else {
    if (bins!==undefined) fail("ERR_INVALID_ARG_VALUE","options");
    if (!Array.isArray(input)) fail("ERR_INVALID_ARG_TYPE","probabilities");
    if (input.length>1001) fail("ERR_OUT_OF_RANGE","probabilities");
    if (input.length<2) fail("ERR_INVALID_ARG_VALUE","probabilities");
    let previous=-1;
    for (const p of input) {
      numeric(p,"probability");
      if (!(p>=0 && p<=1)) fail("ERR_OUT_OF_RANGE","probability");
      if (p<=previous) fail("ERR_INVALID_ARG_VALUE","probabilities");
      probabilities.push(p);
      previous=p;
    }
    if (probabilities[0]!==0 || previous!==1) fail("ERR_INVALID_ARG_VALUE","probabilities");
  }
  if (!["none","hdr","all"].includes(dequantize)) fail("ERR_INVALID_ARG_VALUE","dequantize");
  if (typeof cache!=="boolean") fail("ERR_INVALID_ARG_TYPE","cache");
  if (__CAVETTO_WEB__ || __CAVETTO_CHILD__) return Promise.reject<never>(Object.assign(new Error("Histogram operation is not supported"),{code:"ENOTSUP"}));
  const {taskAsync}=histogramHost();
  const count=data.count,cells=data.buckets();
  let bytes=cache ? cached.get(cells) : undefined;
  if (!bytes) {
    bytes=new Uint8Array(cells.length*24);
    const view=new DataView(bytes.buffer);
    for (const [i,b] of cells.entries()) {
      view.setFloat64(i*24,b.mid,true);
      view.setFloat64(i*24+8,Number(b.width),true);
      view.setBigUint64(i*24+16,b.count,true);
    }
    if (cache) cached.set(cells,bytes);
  }
  const pending:Promise<Estimate>=count ? taskAsync("histogram.qrde",[probabilities,dequantize],bytes) :
    Promise.resolve({quantiles:[],corrections:0});
  return pending.then(({quantiles,corrections})=>{
    const densities=new Float64Array(Math.max(0,quantiles.length-1));
    for (let i=0;i<densities.length;i++) {
      densities[i]=(probabilities[i+1]!-probabilities[i]!)/(quantiles[i+1]!-quantiles[i]!);
    }
    return dict({count,bucketCount:cells.length,probabilities:new Float64Array(probabilities),
      quantiles:new Float64Array(quantiles),densities,corrections,dequantize});
  });
}
class Histogram {
  constructor(token:symbol,d:Data) {
    if (token!==key) fail("ERR_ILLEGAL_CONSTRUCTOR","constructor");
    // A prototype change must not grant or remove recording capability.
    store(this,{data:d,recordable:new.target===RecordableHistogram});
  }
  get countBigInt(){return state(this).count;}
  get count(){return Number(state(this).count);}
  get exceedsBigInt(){return state(this).exceeds;}
  get exceeds(){return Number(state(this).exceeds);}
  get minBigInt(){return state(this).buckets()[0]?.low??maxInt;}
  get min(){return Number(this.minBigInt);}
  get maxBigInt(){
    const b=state(this).buckets().at(-1);
    return b ? b.low+b.width-1n : 0n;
  }
  get max(){return Number(this.maxBigInt);}
  get mean(){return state(this).moments().mean;}
  get stddev(){return state(this).moments().stddev;}
  get skewness(){return state(this).moments().skewness;}
  get kurtosis(){return state(this).moments().kurtosis;}
  get ewmaMean(){return state(this).average;}
  get ewmaStddev(){return Math.sqrt(state(this).variance);}
  get ewmaErrorRate(){return state(this).rate;}
  get resetCount(){return state(this).resetCount;}
  get percentilesBigInt(){return percentiles(state(this));}
  get percentiles(){return new Map([...percentiles(state(this))].map(([p,v])=>[p,Number(v)]));}
  reset(){state(this).reset();}
  snapshot(){return new Histogram(key,state(this).copy());}
  diff(other:Histogram) {
    const d=state(this).copy();
    d.merge(state(other,true),true,true);
    d.resetCount=d.average=d.variance=d.rate=d.alpha=0;
    d.threshold=0n;
    return new Histogram(key,d);
  }
  export(){return state(this).export();}
  percentile(p:number){return Number(state(this).quantile(percent(p)));}
  percentileBigInt(p:number){return state(this).quantile(percent(p));}
  qrde(options:DensityOptions={}) {return distribution(state(this),options);}
  percentileCI(p:number,options:{confidence?:number}={}) {
    const d=state(this);
    const value=Number(d.quantile(percent(p)));
    const c=confidence(options);
    const {taskSync}=histogramHost();
    const count=Number(d.count);
    if (count<2) return dict({value,lower:value,upper:value});
    const [lo,hi]:[number,number]=taskSync("histogram.ranks",[count,p/100,c]);
    return dict({value,lower:Number(d.quantile(lo/count*100)),upper:Number(d.quantile(hi/count*100))});
  }
  percentilesAt(list:number[]) {
    const d=state(this);
    if (!Array.isArray(list)) throw Object.assign(new TypeError(
      'The "percentiles" argument must be an instance of Array. Received '+received(list)),{code:"ERR_INVALID_ARG_TYPE"});
    for (let i=0;i<list.length;i++) {
      numeric(list[i],`percentiles[${i}]`);
      if (Number.isNaN(list[i]) || list[i]!<=0 || list[i]!>100)
        fail("ERR_OUT_OF_RANGE",`percentiles[${i}]`);
    }
    const sorted=[...list].sort((a,b)=>a-b);
    const input=new Float64Array(sorted);
    const result=new Map<number,number>();
    if (!input.length) return result;
    const count=Number(d.count);
    const cells=d.buckets();
    let index=0;
    for (const p of input) {
      const requested=p<100 ? p : 100;
      const target=Math.trunc((requested/100)*count+0.5);
      const rank=Number.isFinite(target) && target>1 ? BigInt(target) : 1n;
      while (index<cells.length && cells[index]!.end<rank) index++;
      const cell=cells[index];
      result.set(p,Number(cell ? cell.low+cell.width-1n : rank));
    }
    return result;
  }
  countAt(x:number) {
    const d=state(this);
    numeric(x,"value");
    return x<0 || !Number.isFinite(x) ? 0 : Number(d.cells.get(d.index(BigInt(Math.trunc(x))))??0n);
  }
  cdf(x:number) {
    const d=state(this);
    numeric(x,"value");
    if (!d.count || x<0) return 0;
    let sum=0n;
    for (const b of d.buckets()) {
      if (Number(b.low)>x) break;
      sum=b.end;
    }
    return Number(sum)/Number(d.count);
  }
  ccdf(x:number){return 1-Histogram.prototype.cdf.call(this,x);}
  linearBuckets(step:number){return group(state(this),step);}
  logBuckets(first:number,base:number){numeric(base,"base");return group(state(this),first,base);}
  burnRate(target:number) {
    const d=state(this);
    numeric(target,"sloTarget");
    if (!(target>0 && target<1)) fail("ERR_OUT_OF_RANGE","sloTarget");
    return d.rate/(1-target);
  }
  ksTest(other:Histogram){return compare(state(this),state(other,true)).ks;}
  cliffsD(other:Histogram) {
    const a=state(this),b=state(other,true);
    return a.count && b.count ? 2*compare(a,b).u/Number(a.count*b.count)-1 : 0;
  }
  mannWhitneyTest(other:Histogram) {
    const a=state(this),b=state(other,true);
    histogramHost();
    const n=Number(a.count),m=Number(b.count),total=n+m;
    if (a===b || !n || !m) return dict({uStatistic:0,zScore:0,pValue:1});
    const {u,ties}=compare(a,b);
    const variance=n*m/12*(total+1-ties/(total*(total-1)));
    const zScore=variance>0 ? (u-n*m/2)/Math.sqrt(variance) : 0;
    return dict({uStatistic:u,zScore,pValue:stats(.95,zScore)[1]});
  }
  meanCI(options:{confidence?:number}={}) {
    const d=state(this), c=confidence(options);
    histogramHost();
    const {mean,stddev}=d.moments(),df=Number(d.count)-1;
    const margin=df>0 ? stats(c,0,df)[0]*stddev/Math.sqrt(df) : NaN;
    return dict({mean,lower:mean-margin,upper:mean+margin});
  }
  cohensD(other:Histogram) {
    const a=state(this),b=state(other,true);
    const n=Number(a.count),m=Number(b.count);
    if (n<2 || m<2) return 0;
    const x=a.moments(),y=b.moments();
    const pooled=Math.sqrt((n*x.stddev**2+m*y.stddev**2)/(n+m-2));
    return pooled ? (x.mean-y.mean)/pooled : 0;
  }
  welchTest(other:Histogram,options:{confidence?:number}={}) {
    const a=state(this),b=state(other,true),c=confidence(options);
    histogramHost();
    const n=Number(a.count),m=Number(b.count);
    const x=a.moments(),y=b.moments();
    const left=x.stddev**2/(n-1),right=y.stddev**2/(m-1);
    const diff=x.mean-y.mean, error=Math.sqrt(left+right);
    if (n<2 || m<2 || a===b || !error) return dict({tStatistic:0,degreesOfFreedom:0,pValue:1,
      confidenceInterval:dict({lower:0,upper:0})});
    const tStatistic=diff/error;
    const degreesOfFreedom=(left+right)**2/(left**2/(n-1)+right**2/(m-1));
    const [t,pValue]=stats(c,tStatistic,degreesOfFreedom);
    return dict({tStatistic,degreesOfFreedom,pValue,
      confidenceInterval:dict({lower:diff-t*error,upper:diff+t*error})});
  }
  toJSON() {
    const {count,min,max,mean,exceeds,stddev,skewness,kurtosis,ewmaMean,ewmaStddev,ewmaErrorRate}=this;
    return {count,min,max,mean,exceeds,stddev,skewness,kurtosis,ewmaMean,ewmaStddev,ewmaErrorRate,
      percentiles:Object.fromEntries(this.percentiles)};
  }
  [Symbol.for("nodejs.util.inspect.custom")](depth:number) {
    return depth<0 ? "["+this.constructor.name+"]" : "Histogram "+inspect(this.toJSON());
  }
}
class RecordableHistogram extends Histogram {
  record(value:number|bigint){recordable(this).record(positive(value));}
  recordDelta() {
    const d=recordable(this), time=process.hrtime.bigint();
    if (d.lastTime!==undefined && time>d.lastTime) d.record(time-d.lastTime);
    d.lastTime=time;
  }
  recordCorrected(value:number|bigint,expectedInterval:number|bigint) {
    const d=recordable(this);
    const val=positive(value);
    if (typeof value!==typeof expectedInterval) fail("ERR_INVALID_ARG_TYPE","expectedInterval");
    const interval=positive(expectedInterval,"expectedInterval");
    d.record(val);
    if (val>d.highest) return;
    // Batch the corrected samples that share an HDR cell.
    for (let x=val-interval;x>=interval;) {
      const {low}=d.range(d.index(x));
      const floor=low>interval ? low : interval;
      const n=1n+(x-floor)/interval;
      d.record(x,n);
      x-=n*interval;
    }
  }
  add(other:RecordableHistogram){recordable(this).merge(recordable(other,true));}
  subtract(other:RecordableHistogram){recordable(this).merge(recordable(other,true),true);}
}
// The derived class adds methods only. Invoke the trusted initializer directly
// so a replaced superclass cannot intercept the internal key or measurement.
const construct=Reflect.construct;
function createRecordable(data:Data): RecordableHistogram {
  return construct(Histogram,[key,data],RecordableHistogram) as RecordableHistogram;
}
export function createHistogram(options:Options={}) { return createRecordable(new Data(options)); }
export function importHistogram(bytes:Uint8Array) { return createRecordable(decode(bytes)); }
export function isRecordable(value:unknown): value is RecordableHistogram {
  return read(value as object)?.recordable===true;
}
// Structured clone shares the native measurement, but never gives recipients
// access to the source monitor's timer.
export function cloneHistogram(value:unknown) {
  const slot=read(value as object);
  if (!slot) return undefined;
  return slot.recordable ? createRecordable(slot.data) : new Histogram(key,slot.data);
}

type WindowOptions=Options & {chunks:number;chunkDuration?:number;recordsPerChunk?:number};
type WindowState={layout:Data; chunks:number; duration:bigint; records:number;
  time:bigint; current:number; queue:Data[]};
const windows=new WeakMap<SlidingWindowHistogram,WindowState>();
function windowState(h:SlidingWindowHistogram) {
  const w=windows.get(h);
  if (!w) fail("ERR_INVALID_THIS","SlidingWindowHistogram");
  if (w.duration) {
    const elapsed=(process.hrtime.bigint()-w.time)/w.duration;
    if (elapsed>0n) {
      w.time+=elapsed*w.duration;
      rotate(w,Math.min(w.chunks,Number(elapsed)));
    }
  }
  return w;
}
function rotate(w:WindowState,n:number) {
  w.queue.splice(0,Math.max(0,w.queue.length+n-w.chunks));
  for (let i=0;i<n;i++) w.queue.push(w.layout.blank());
  w.current=0;
}
class SlidingWindowHistogram {
  constructor(token:symbol,w:WindowState) {
    if (token!==key) fail("ERR_ILLEGAL_CONSTRUCTOR","constructor");
    windows.set(this,w);
    markAsUncloneable(this);
    markAsUntransferable(this);
  }
  record(value:number|bigint) {
    const w=windowState(this);
    const val=positive(value);
    if (w.records && w.current>=w.records) rotate(w,1);
    w.queue.at(-1)!.record(val);
    w.current++;
  }
  snapshot() {
    const w=windowState(this);
    const result=w.layout.blank();
    for (const d of w.queue) result.merge(d);
    return new Histogram(key,result);
  }
  reset() {
    const w=windowState(this);
    w.queue.length=0;
    rotate(w,1);
    w.time=w.duration ? process.hrtime.bigint() : 0n;
  }
}
export function createSlidingWindowHistogram(options:WindowOptions) {
  object(options);
  const {chunks,chunkDuration,recordsPerChunk,lowest=1,highest=Number.MAX_SAFE_INTEGER,figures=3}=options;
  integer(chunks,"chunks",1024);
  const layout=new Data({lowest,highest,figures});
  if ((chunkDuration===undefined)===(recordsPerChunk===undefined)) fail("ERR_INVALID_ARG_VALUE","options");
  if (chunkDuration!==undefined) integer(chunkDuration,"chunkDuration",18446744073709);
  if (recordsPerChunk!==undefined) integer(recordsPerChunk,"recordsPerChunk");
  return new SlidingWindowHistogram(key,{layout,chunks,records:recordsPerChunk??0,
    duration:BigInt(chunkDuration??0)*1000000n,time:chunkDuration ? process.hrtime.bigint() : 0n,current:0,queue:[layout.blank()]});
}

class ELDHistogram extends Histogram {
  #stop:(()=>void)|undefined;
  constructor(token:symbol,readonly resolution:number,readonly perIteration:boolean) {
    super(token,new Data({highest:3600000000000,figures:3}));
  }
  enable() {
    if (this.#stop) return false;
    const d=state(this);
    let last=process.hrtime.bigint();
    const sample=()=>{
      const time=process.hrtime.bigint();
      if (time>last) d.record(time-last);
      last=time;
    };
    if (this.perIteration) {
      const {iterations}=histogramHost();
      iterations.add(sample);
      this.#stop=()=>iterations.delete(sample);
    } else {
      const timer=setInterval(sample,this.resolution);
      timer.unref();
      this.#stop=()=>clearInterval(timer);
    }
    return true;
  }
  disable() {
    if (!this.#stop) return false;
    this.#stop();
    this.#stop=undefined;
    return true;
  }
  [Symbol.dispose]() { this.disable(); }
}
export function monitorEventLoopDelay(options:{samplePerIteration?:boolean;resolution?:number}={}) {
  object(options);
  const {samplePerIteration=false,resolution=10}=options;
  if (typeof samplePerIteration!=="boolean") fail("ERR_INVALID_ARG_TYPE","samplePerIteration");
  integer(resolution,"resolution");
  histogramHost();
  return new ELDHistogram(key,resolution,samplePerIteration);
}

// The bootstrap is minified, but the public constructor names are observable.
for (const [name,type] of Object.entries({Histogram,RecordableHistogram,ELDHistogram,SlidingWindowHistogram})) {
  Object.defineProperty(type,"name",{value:name,configurable:true});
}
