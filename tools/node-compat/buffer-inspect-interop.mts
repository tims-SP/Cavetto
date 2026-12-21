// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-buffer-inspect-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const buffer=process.getBuiltinModule('buffer');
const Buffer=buffer.Buffer;
const util=process.getBuiltinModule('util');
const warnings=[];
process.on('warning',w=>warnings.push({name:w.name,code:w.code,message:w.message}));

function errInfo(err){
  return {isError:err instanceof Error,name:err&&err.name,code:err&&err.code,message:err&&err.message};
}
function capture(fn){
  try{return {ok:true,value:fn()};}
  catch(err){return {ok:false,error:errInfo(err)};}
}

function run(){
  const state={};
  const custom=Symbol.for('nodejs.util.inspect.custom');

  // 1. Descriptors and identity
  const inspectDesc=Object.getOwnPropertyDescriptor(Buffer.prototype,'inspect');
  const symDesc=Object.getOwnPropertyDescriptor(Buffer.prototype,custom);
  state.desc={
    inspectEnumerable:inspectDesc&&inspectDesc.enumerable,
    inspectWritable:inspectDesc&&inspectDesc.writable,
    inspectConfigurable:inspectDesc&&inspectDesc.configurable,
    inspectName:Buffer.prototype.inspect&&Buffer.prototype.inspect.name,
    inspectLength:Buffer.prototype.inspect&&Buffer.prototype.inspect.length,
    symEnumerable:symDesc&&symDesc.enumerable,
    symWritable:symDesc&&symDesc.writable,
    symConfigurable:symDesc&&symDesc.configurable,
    sameFunction:Buffer.prototype.inspect===Buffer.prototype[custom],
    symbol:symDesc&&typeof symDesc.value,
  };
  state.keys={
    hasOwnInspect:Object.hasOwn(Buffer.prototype,'inspect'),
    hasOwnSymbol:Object.hasOwn(Buffer.prototype,custom),
    ownNames:Object.getOwnPropertyNames(Buffer.prototype).includes('inspect'),
  };

  // 2. Basic formatting
  state.basic={
    abc:util.inspect(Buffer.from('abc')),
    empty:util.inspect(Buffer.alloc(0)),
    bytes:util.inspect(Buffer.from([0,1,0x0a,0xff])),
    long:util.inspect(Buffer.from('x'.repeat(51))),
    exactly50:util.inspect(Buffer.from('x'.repeat(50))),
    direct:Buffer.from('abc').inspect(),
    directArgs:Buffer.from('abc').inspect(1,{}),
  };

  // 3. Byte caps
  const setMax=capture(()=>{buffer.INSPECT_MAX_BYTES=2;return buffer.INSPECT_MAX_BYTES;});
  state.cap={
    set:setMax,
    twoOfFour:util.inspect(Buffer.from('1234')),
    twoOfTwo:util.inspect(Buffer.from('12')),
    twoOfOne:util.inspect(Buffer.from('1')),
    zeroOfFive:(()=>{buffer.INSPECT_MAX_BYTES=0;return util.inspect(Buffer.from('12345'));})(),
    zeroOfZero:util.inspect(Buffer.alloc(0)),
    frac:(()=>{buffer.INSPECT_MAX_BYTES=2.5;return util.inspect(Buffer.from('1234'));})(),
    infinity:(()=>{buffer.INSPECT_MAX_BYTES=Infinity;return util.inspect(Buffer.from('1234'));})(),
    invalidNeg:capture(()=>{buffer.INSPECT_MAX_BYTES=-1;}),
    invalidNaN:capture(()=>{buffer.INSPECT_MAX_BYTES=NaN;}),
    invalidType:capture(()=>{buffer.INSPECT_MAX_BYTES='3';}),
  };
  buffer.INSPECT_MAX_BYTES=50;
  state.cap.afterReset=util.inspect(Buffer.from('x'.repeat(51)));

  // 4. Custom own props
  const withProps=Buffer.from('12');
  withProps.foo=1;
  withProps.str='hi';
  withProps.arr=[1,'a'];
  withProps.nested={a:1};
  withProps.inspect=undefined;
  state.props={
    inspect:util.inspect(withProps),
    hidden:util.inspect(Object.assign(Buffer.from([1]),{visible:2})),
    hiddenShown:(()=>{const b=Buffer.from([1]);Object.defineProperty(b,'secret',{value:3,enumerable:false});return util.inspect(b,{showHidden:true});})(),
    hiddenDefault:(()=>{const b=Buffer.from([1]);Object.defineProperty(b,'secret',{value:3,enumerable:false});return util.inspect(b);})(),
    emptyWithProps:(()=>{const b=Buffer.alloc(0);b.prop=123;return util.inspect(b);})(),
    indexProp:(()=>{const b=Buffer.from('1234');b[1]=9;return util.inspect(b);})(),
    dashKey:(()=>{const b=Buffer.from([1]);b['a-b']=2;return util.inspect(b);})(),
    symbolKey:(()=>{const b=Buffer.from([1]);b[Symbol.for('x')]=2;b.b=3;return util.inspect(b);})(),
    withCap:(()=>{buffer.INSPECT_MAX_BYTES=2;const r=util.inspect(Buffer.from('1234'));buffer.INSPECT_MAX_BYTES=50;return r;})(),
    capWithProp:(()=>{buffer.INSPECT_MAX_BYTES=2;const b=Buffer.from('1234');b.prop=7;const r=util.inspect(b);buffer.INSPECT_MAX_BYTES=50;return r;})(),
  };

  // 5. Custom inspect line on instance
  const own=Buffer.from([1,2]);
  own.inspect=function customFn(){return 'OWN';};
  state.ownCustom={inspect:util.inspect(own),ret:own.inspect(),same:own.inspect===Buffer.prototype.inspect};
  const symOwn=Buffer.from([1,2]);
  symOwn[custom]=undefined;
  state.symUndefined=util.inspect(symOwn);

  // 6. Direct prototype calls on views and invalid receivers
  state.proto={
    buffer:capture(()=>Buffer.prototype.inspect.call(Buffer.from('ab'))),
    uint8:capture(()=>Buffer.prototype.inspect.call(new Uint8Array([1,2]))),
    uint16:capture(()=>Buffer.prototype.inspect.call(new Uint16Array([0x4121]))),
    float32:capture(()=>Buffer.prototype.inspect.call(new Float32Array([1,2]))),
    dataView:capture(()=>Buffer.prototype.inspect.call(new DataView(new ArrayBuffer(3)))),
    null:capture(()=>Buffer.prototype.inspect.call(null)),
    undefined:capture(()=>Buffer.prototype.inspect.call(undefined)),
    plain:capture(()=>Buffer.prototype.inspect.call({})),
    array:capture(()=>Buffer.prototype.inspect.call([])),
    string:capture(()=>Buffer.prototype.inspect.call('ab')),
    arrayLike:capture(()=>Buffer.prototype.inspect.call({length:2})),
    prototype:capture(()=>Buffer.prototype.inspect.call(Buffer.prototype)),
  };

  // 7. Constructor name handling
  const named=Buffer.from([1]);
  Object.defineProperty(named,'constructor',{value:function Foo(){}});
  state.ctor={
    fn:util.inspect(named),
    obj:(()=>{const b=Buffer.from([1]);Object.defineProperty(b,'constructor',{value:{name:'Bar'}});return util.inspect(b);})(),
    throwing:(()=>{const b=Buffer.from([1]);Object.defineProperty(b,'constructor',{get(){throw new Error('boom');}});return util.inspect(b);})(),
  };

  // 8. SlowBuffer
  const slow=buffer.SlowBuffer;
  state.slow={
    type:typeof slow,
    name:slow&&slow.name,
    length:slow&&slow.length,
    hasOwnPrototype:Object.hasOwn(slow,'prototype'),
    desc:Object.getOwnPropertyDescriptor(buffer,'SlowBuffer')&&{
      writable:Object.getOwnPropertyDescriptor(buffer,'SlowBuffer').writable,
      enumerable:Object.getOwnPropertyDescriptor(buffer,'SlowBuffer').enumerable,
      configurable:Object.getOwnPropertyDescriptor(buffer,'SlowBuffer').configurable,
    },
  };
  const sb=slow(4);
  state.slow.instance={
    isBuffer:sb instanceof Buffer,
    isProto:Object.getPrototypeOf(sb)===Buffer.prototype,
    length:sb.length,
    bufferLength:sb.buffer.byteLength,
    bytes:Array.from(sb.fill(1)),
  };
  state.slow.zero=slow(0).length;
  state.slow.negativeZero=Object.is(slow(-0).length,0);
  state.slow.fraction=slow(3.5).length;
  state.slow.newInstance=(()=>{const b=new slow(2);return b instanceof Buffer&&b.length===2;})();
  state.slow.invalid={
    none:capture(()=>slow()),
    undef:capture(()=>slow(undefined)),
    null:capture(()=>slow(null)),
    object:capture(()=>slow({})),
    str:capture(()=>slow('6')),
    bool:capture(()=>slow(true)),
    symbol:capture(()=>slow(Symbol('s'))),
    bigint:capture(()=>slow(1n)),
    nan:capture(()=>slow(NaN)),
    infinity:capture(()=>slow(Infinity)),
    negative:capture(()=>slow(-1)),
    tooBig:capture(()=>slow(buffer.kMaxLength+1)),
  };
  state.slow.allocUnsafeSlowDiffers=Buffer.allocUnsafeSlow!==slow;

  state.limit=buffer.kMaxLength;


  return state;
}

const payload=run();
process.nextTick(()=>{
payload.warnings=warnings.filter(w=>w.code==="DEP0030");
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{
  console.log("result="+answer);
}
});`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  const outer=JSON.parse(line);
  assert.equal(outer.status,"PASS",outer.payload);
  return JSON.parse(outer.payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.equal(ref.warnings.length,1);
  assert.equal(ref.basic.abc,"<Buffer 61 62 63>");
  assert.equal(ref.cap.twoOfFour,"<Buffer 31 32 ... 2 more bytes>");
  assert.equal(ref.cap.invalidNeg.ok,false);
  assert.equal(ref.cap.invalidNeg.error.code,"ERR_OUT_OF_RANGE");
  assert.equal(ref.cap.invalidType.error.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.props.inspect,"<Buffer 31 32, foo: 1, str: 'hi', arr: [ 1, 'a' ], nested: { a: 1 }, inspect: undefined>");
  assert.equal(ref.ownCustom.inspect,"<Buffer 01 02, inspect: [Function: customFn]>");
  assert.equal(ref.ownCustom.ret,"OWN");
  assert.equal(ref.slow.invalid.str.ok,false);
  assert.equal(ref.slow.invalid.str.error.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.slow.invalid.nan.error.code,"ERR_OUT_OF_RANGE");
  assert.equal(ref.slow.invalid.tooBig.error.code,"ERR_OUT_OF_RANGE");
  // Each runtime must give the exact range and rejected size for its own allocator.
  // Node exposes Number.MAX_SAFE_INTEGER, buffer@6 uses signed 32-bit lengths.
  function checked(result: typeof ref, limit: number) {
    assert.equal(result.limit,limit);
    const {tooBig,negative,nan,infinity,...types}=result.slow.invalid;
    for(const [error,value] of [[tooBig,String(limit+1).replace(/\B(?=(\d{3})+(?!\d))/g,"_")],
                              [negative,"-1"],[nan,"NaN"],[infinity,"Infinity"]]) {
      assert.deepEqual(error,{ok:false,error:{isError:true,name:"RangeError",code:"ERR_OUT_OF_RANGE",
        message:'The value of "size" is out of range. It must be >= 0 && <= '+limit+'. Received '+value}});
    }
    return {...result,limit:"checked",slow:{...result.slow,invalid:types}};
  }
  assert.deepEqual(checked(actual,0x7fffffff),checked(ref,Number.MAX_SAFE_INTEGER));
  console.log(JSON.stringify({status:"PASS",nodeMax:ref.limit,hostMax:actual.limit}));
}finally{rmSync(dir,{recursive:true,force:true})}
