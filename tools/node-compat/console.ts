// Spec: docs/specs/node-compat.md
import {type InspectOptions} from "node:util";
import {formatWithOptions, display, optionError} from "./util-format";
import {tableText} from "./console-table";
import {shouldColorize} from "./tty-output.ts";

type Sink = {
  write(text: string, callback?:(err?:Error|null)=>void): unknown;
  isTTY?:boolean;
  once?(event:"error",listener:(err:Error)=>void):unknown;
  listenerCount?(event:"error"):number;
};
type Options = {
  stdout: Sink; stderr?: Sink | undefined; groupIndentation?: number; ignoreErrors?: boolean;
  inspectOptions?: InspectOptions | Map<Sink,InspectOptions>; colorMode?:boolean|"auto";
};
type Level = "log" | "info" | "debug" | "warn" | "error";
function ignore() {}
// Node derives the trace and printable timer labels separately. User
// objects can observe each conversion and the string conversion hint.
function timerLabel(label: string) {
  void `time::${label}`;
  return `${label}`;
}

function duration(ms:number) {
  if(ms<1000) return Number(ms.toFixed(3))+"ms";
  if(ms<60000) return (ms/1000).toFixed(3)+"s";
  const rounded=Math.round(ms);
  const minutes=Math.floor(rounded/60000);
  const tail=((rounded%60000)/1000).toFixed(3).padStart(6,"0");
  return minutes>=60 ? Math.floor(minutes/60)+":"+String(minutes%60).padStart(2,"0")+":"+tail+" (h:mm:ss.mmm)" :
    minutes+":"+tail+" (m:ss.mmm)";
}
class Output {
  readonly #counts = new Map<string, number>();
  readonly _times = new Map<string, number>();
  readonly #indent: number;
  #depth = 0;
  _stdout: Sink;
  _stderr: Sink;
  readonly #options:Options;
  readonly #onerror = new WeakMap<Sink,(err?:Error|null)=>void>();

  constructor(stream: Sink | Options, stderr?: Sink, ignoreErrors=true) {
    const options:Options = stream && typeof stream==="object" && "stdout" in stream ?
      stream : {stdout: stream as Sink, stderr,ignoreErrors};
    this.#options=options;
    const {stdout,stderr:errorStream=stdout}=options;
    this._stdout=stdout;
    this._stderr=errorStream;
    for (const [name,sink] of [["stdout",this._stdout],["stderr",this._stderr]] as const) {
      if(typeof sink?.write!=="function") throw Object.assign(
        new TypeError("Console expects a writable stream instance for "+name), {code:"ERR_CONSOLE_WRITABLE_STREAM"});
    }
    const {colorMode,groupIndentation=2}=options;
    if(colorMode!==undefined && colorMode!=="auto" && typeof colorMode!=="boolean") {
      throw Object.assign(new TypeError("The argument 'colorMode' must be one of: 'auto', true, false. Received "+display(colorMode,{})),{code:"ERR_INVALID_ARG_VALUE"});
    }
    if(typeof groupIndentation!=="number") throw Object.assign(new TypeError("groupIndentation must be a number"),{code:"ERR_INVALID_ARG_TYPE"});
    if(!Number.isInteger(groupIndentation)||groupIndentation<0||groupIndentation>1000) {
      throw Object.assign(new RangeError("groupIndentation must be an integer >= 0 && <= 1000"),{code:"ERR_OUT_OF_RANGE"});
    }
    const inspect=options.inspectOptions;
    if(inspect!==undefined) {
      if(!inspect || typeof inspect!=="object" || Array.isArray(inspect)) throw optionError("options.inspectOptions",inspect);
      const settings=inspect instanceof Map ? Map.prototype.values.call(inspect) : [inspect];
      for(const entry of settings) {
        if(entry.colors!==undefined && colorMode!==undefined) {
          throw Object.assign(new TypeError('Option "options.inspectOptions.color" cannot be used in combination with option "colorMode"'),{code:"ERR_INCOMPATIBLE_OPTION_PAIR"});
        }
      }
    }
    this.#indent=groupIndentation;
    for(const name of Object.getOwnPropertyNames(Output.prototype)){
      if(name==="constructor") continue;
      const method=Reflect.get(this,name);
      if(typeof method!=="function") continue;
      const bound=method.bind(this);
      Object.defineProperty(bound,"name",{value:name,configurable:true});
      Object.defineProperty(this,name,{value:bound,configurable:true,writable:true,enumerable:true});
    }
  }
  #inspect(sink:Sink):InspectOptions {
    const {inspectOptions,colorMode}=this.#options;
    const colors=typeof colorMode==="boolean"?colorMode:shouldColorize(sink);
    const options={...(inspectOptions instanceof Map?inspectOptions.get(sink):inspectOptions)};
    if(options.colors===undefined) options.colors=colors;
    return options;
  }
  #onerrorFor(sink:Sink) {
    let handler=this.#onerror.get(sink);
    if(!handler) {
      handler=err=>{
        if(err && !sink.listenerCount?.("error")) sink.once?.("error",ignore);
      };
      this.#onerror.set(sink,handler);
    }
    return handler;
  }
  #print(sink:Sink,args:unknown[]){
    const message=args.length===1 && typeof args[0]==="string"?args[0]:formatWithOptions(this.#inspect(sink),...args);
    const prefix=" ".repeat(this.#indent*this.#depth);
    const text=prefix+message.replaceAll("\n","\n"+prefix)+"\n";
    if(this.#options.ignoreErrors===false) return void sink.write(text);
    try {
      sink.write(text,this.#onerrorFor(sink));
    } catch(e) {
      if(e instanceof Error && /stack size|too much recursion/i.test(e.message)) throw e;
    }
  }
  log(...args:unknown[]) {this.#print(this._stdout,args);}
  info(...args:unknown[]) {this.#print(this._stdout,args);}
  debug(...args:unknown[]) {this.#print(this._stdout,args);}
  warn(...args:unknown[]) {this.#print(this._stderr,args);}
  error(...args:unknown[]) {this.#print(this._stderr,args);}
  dir(value:unknown,options?:InspectOptions) {
    this.#print(this._stdout,[display(value,{customInspect:false,...this.#inspect(this._stdout),...options})]);
  }
  declare dirxml: Output["log"];
  clear(){
    if(this._stdout.isTTY && process.env.TERM!=="dumb") this._stdout.write("\x1b[1;1H\x1b[0J");
  }
  table(data:unknown,properties?:string[]) {
    this.log(tableText(data,properties,()=>this.#inspect(this._stdout)));
  }
  assert(condition:unknown,...args:unknown[]) {
    if (condition) return;
    if (typeof args[0] === "string") args[0] = "Assertion failed: " + args[0];
    else args.unshift("Assertion failed");
    this.warn(...args);
  }
  trace(...args:unknown[]) {
    const message=args.length===1 && typeof args[0]==="string"?args[0]:formatWithOptions(this.#inspect(this._stderr),...args);
    const err=new Error(message);
    err.name="Trace";
    if("captureStackTrace" in Error && typeof Error.captureStackTrace==="function") {
      Error.captureStackTrace(err,Output.prototype.trace);
    }
    const header=message===""?"Trace":"Trace: "+message;
    const stack=err.stack;
    this.error(!stack?header:stack===header || stack.startsWith(header+"\n")?stack:header+"\n"+stack);
  }
  count(label="default") {
    label=`${label}`;
    const next=(this.#counts.get(label)??0)+1;
    this.#counts.set(label,next);
    this.log(label+": "+next);
  }
  countReset(label="default") {
    if(!this.#counts.has(label)) {
      process.emitWarning(`Count for '${label}' does not exist`);
      return;
    }
    this.#counts.delete(`${label}`);
  }
  time(label="default") {
    label=timerLabel(label);
    if(this._times.has(label)) process.emitWarning("Label '"+label+"' already exists for console.time()");
    else this._times.set(label,performance.now());
  }
  #elapsed(method:string,label:string,args:unknown[]) {
    const start=this._times.get(label);
    if(start===undefined) process.emitWarning("No such label '"+label+"' for console."+method+"()");
    else this.log("%s: %s",label,duration(performance.now()-start),...args);
  }
  timeLog(label="default",...args:unknown[]) {this.#elapsed("timeLog",timerLabel(label),args);}
  timeEnd(label="default") {
    label=timerLabel(label);
    this.#elapsed("timeEnd",label,[]);
    this._times.delete(label);
  }
  group(...args:unknown[]) {
    if(args.length) this.log(...args);
    this.#depth++;
  }
  declare groupCollapsed: Output["group"];
  groupEnd() {this.#depth=Math.max(0,this.#depth-1);}
}

Object.defineProperties(Output.prototype,{
  dirxml: {value:Output.prototype.log,writable:true,enumerable:true,configurable:true},
  groupCollapsed: {value:Output.prototype.group,writable:true,enumerable:true,configurable:true},
});

export const Console=new Proxy(Output,{
  apply(target,_this,args){return Reflect.construct(target,args);}
});
Object.defineProperty(Output,"name",{value:"Console",configurable:true});
Object.defineProperty(Output.prototype,"constructor",{value:Console,writable:true,configurable:true});

export function createConsole(host: Pick<typeof console,Level>) {
  return Object.assign(new Console(
    {write:text=>host.log(text.slice(0,-1))},
    {write:text=>host.error(text.slice(0,-1))}
  ),{Console});
}
