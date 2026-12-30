// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-buffer-arraybuffer-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const Buffer=process.getBuiltinModule('buffer').Buffer;
const hostBuffer=globalThis.Buffer;

function errInfo(err){
  return {
    isError:err instanceof Error,
    name:err&&err.name,
    code:err&&err.code,
    message:err&&err.message,
    ctor:err&&err.constructor&&err.constructor.name,
  };
}

function capture(fn){
  try{
    const value=fn();
    return {ok:true,value};
  }catch(err){
    return {ok:false,error:errInfo(err)};
  }
}

function run(){
  const state={};

  // 1. Identity: require/module Buffer and global Buffer
  state.sameIdentity=Buffer===hostBuffer;
  state.globalIsBuffer=typeof hostBuffer==="function";
  state.bufferConstructorName=Buffer.name;
  state.bufferConstructorLength=Buffer.length;
  state.bufferConstructorProtoIsFunction=Buffer.prototype instanceof Object;
  state.fromIsFunction=Buffer.from instanceof Function;
  state.protoConstructorIsBuffer=Buffer.prototype.constructor===Buffer;
  state.globalProtoMatch=hostBuffer&&hostBuffer.prototype===Buffer.prototype;

  // 2. Basic ArrayBuffer view + overlap writes
  {
    const LENGTH=16;
    const ab=new ArrayBuffer(LENGTH);
    const dv=new DataView(ab);
    const ui=new Uint8Array(ab);
    const buf=Buffer.from(ab);
    state.basic={
      instanceofBuffer:buf instanceof Buffer,
      parentIsBuffer:buf.parent===buf.buffer,
      bufferIsAb:buf.buffer===ab,
      length:buf.length,
      byteLength:buf.byteLength,
      byteOffset:buf.byteOffset,
    };
    buf.fill(0xC);
    let uiMatches=true;
    for(let i=0;i<LENGTH;i++){if(ui[i]!==0xC)uiMatches=false;ui[i]=0xF;if(buf[i]!==0xF)uiMatches=false;}
    state.basic.uiMatches=uiMatches;
    buf.writeUInt32LE(0xF00,0);
    buf.writeUInt32BE(0xB47,4);
    buf.writeDoubleLE(3.1415,8);
    state.basic.dvLe=dv.getUint32(0,true);
    state.basic.dvBe=dv.getUint32(4);
    state.basic.dvF64=dv.getFloat64(8,true);
    state.basic.ui0=ui[0];
    state.basic.ui4=ui[4];
  }

  // 3. offset and length arguments, overlap mutation
  {
    const ab=new Uint8Array(5);
    ab[0]=1;ab[1]=2;ab[2]=3;ab[3]=4;ab[4]=5;
    const buf=Buffer.from(ab.buffer,1,3);
    state.slice={
      length:buf.length,
      bytes:Array.from(buf),
      byteOffset:buf.byteOffset,
      bufferIsAb:buf.buffer===ab.buffer,
    };
    buf[0]=9;
    state.slice.overlap=ab[1];
    state.boundsOffset=capture(()=>Buffer.from(ab.buffer,6));
    state.boundsLength=capture(()=>Buffer.from(ab.buffer,3,6));
  }

  // 4. Legacy Buffer(ab) and new Buffer(ab)
  {
    const ab=new Uint8Array(5);
    ab[0]=1;ab[1]=2;ab[2]=3;ab[3]=4;ab[4]=5;
    const legacy=Buffer(ab.buffer,1,3);
    state.legacy={
      length:legacy.length,
      bytes:Array.from(legacy),
      byteOffset:legacy.byteOffset,
    };
    legacy[0]=9;
    state.legacy.overlap=ab[1];
    state.legacyBoundsOffset=capture(()=>Buffer(ab.buffer,6));
    state.legacyBoundsLength=capture(()=>Buffer(ab.buffer,3,6));

    const fresh=new Buffer(ab.buffer,1,3);
    state.newBuffer={
      length:fresh.length,
      bytes:Array.from(fresh),
      byteOffset:fresh.byteOffset,
    };
    fresh[1]=7;
    state.newBuffer.overlap=ab[2];

    state.newBufferFull=capture(()=>new Buffer(ab.buffer));
    state.newBufferNoNew=capture(()=>Buffer(ab.buffer));
    state.bufferCallIsBuffer=Buffer(ab.buffer) instanceof Buffer;
    state.newBufferCallIsBuffer=new Buffer(ab.buffer) instanceof Buffer;
  }

  // 5. Fraught numeric offset coercion
  {
    const ab=new ArrayBuffer(10);
    const expected=Buffer.from(ab,0);
    state.fractions={
      str:capture(()=>Buffer.from(ab,"fhqwhgads")).ok,
      nan:capture(()=>Buffer.from(ab,NaN)).ok,
      obj:capture(()=>Buffer.from(ab,{})).ok,
      arr:capture(()=>Buffer.from(ab,[])).ok,
    };
    state.fractions.strEqual=Buffer.from(ab,"fhqwhgads").equals(expected);
    state.fractions.bounds=[[-0.5,4.4],[-1.5,2],[1.2,2.99],[1.5],[0.5,4],[1.9,2.2],[1.5,2.5],[0.3,-1]].map(args=>
      capture(()=>{const b=Buffer.from(new ArrayBuffer(4),...args);return [b.byteOffset,b.length]}));
    state.fractions.nanEqual=capture(()=>Buffer.from(ab,NaN)).ok&&Buffer.from(ab,NaN).length===expected.length;
    state.fractions.objEqual=capture(()=>Buffer.from(ab,{})).ok&&Buffer.from(ab,{}).length===expected.length;
    state.fractions.arrEqual=capture(()=>Buffer.from(ab,[])).ok&&Buffer.from(ab,[]).length===expected.length;

    state.fractions.arrayOne=capture(()=>Buffer.from(ab,[1]));
    if(state.fractions.arrayOne.ok){
      state.fractions.arrayOneOffset=state.fractions.arrayOne.value.byteOffset;
      state.fractions.arrayOneLength=state.fractions.arrayOne.value.length;
    }
    state.fractions.infinity=capture(()=>Buffer.from(ab,Infinity));

    const expectedLen=Buffer.from(ab,0,0);
    state.lengths={
      strLength:capture(()=>Buffer.from(ab,0,"fhqwhgads")).ok&&Buffer.from(ab,0,"fhqwhgads").length===expectedLen.length,
      nanLength:capture(()=>Buffer.from(ab,0,NaN)).ok&&Buffer.from(ab,0,NaN).length===expectedLen.length,
      objLength:capture(()=>Buffer.from(ab,0,{})).ok&&Buffer.from(ab,0,{}).length===expectedLen.length,
      arrLength:capture(()=>Buffer.from(ab,0,[])).ok&&Buffer.from(ab,0,[]).length===expectedLen.length,
    };
    state.lengths.arrayOne=capture(()=>Buffer.from(ab,0,[1]));
    if(state.lengths.arrayOne.ok){
      state.lengths.arrayOneLength=state.lengths.arrayOne.value.length;
    }
    state.lengths.infinity=capture(()=>Buffer.from(ab,0,Infinity));
  }

  // 6. Fractional offsets/lengths
  {
    const ab=new Uint8Array(10);
    for(let i=0;i<10;i++)ab[i]=i+1;
    state.fractionOffset=capture(()=>Buffer.from(ab.buffer,1.9,2.9));
    if(state.fractionOffset.ok){
      state.fractionOffset.offset=state.fractionOffset.value.byteOffset;
      state.fractionOffset.length=state.fractionOffset.value.length;
      state.fractionOffset.bytes=Array.from(state.fractionOffset.value);
    }
    state.fractionNegativeOffset=capture(()=>Buffer.from(ab.buffer,-1));
    state.fractionNegativeBoth=capture(()=>Buffer.from(ab.buffer,-1,-1));
  }

  // 7. Negative offsets and out-of-bounds
  {
    const ab=new Uint8Array(5);
    for(let i=0;i<5;i++)ab[i]=i+1;
    state.negativeOffset=capture(()=>Buffer.from(ab.buffer,-1));
    state.negativeLength=capture(()=>Buffer.from(ab.buffer,0,-1));
    state.negativeOffsetLegacy=capture(()=>Buffer(ab.buffer,-1));
    state.negativeLengthLegacy=capture(()=>Buffer(ab.buffer,0,-1));
    state.tooLargeOffset=capture(()=>Buffer.from(ab.buffer,5));
    state.tooLargeLength=capture(()=>Buffer.from(ab.buffer,0,6));
    state.tooLargeBoth=capture(()=>Buffer.from(ab.buffer,4,6));
    state.offsetZeroLength=capture(()=>Buffer.from(ab.buffer,5,0));
    state.offsetZeroLengthBytes=state.offsetZeroLength.ok?Array.from(state.offsetZeroLength.value):null;
    state.offsetFourLengthOne=capture(()=>Buffer.from(ab.buffer,4,1));
    if(state.offsetFourLengthOne.ok){
      state.offsetFourLengthOne.bytes=Array.from(state.offsetFourLengthOne.value);
      state.offsetFourLengthOne.offset=state.offsetFourLengthOne.value.byteOffset;
    }
  }

  // 8. Forged ArrayBuffer subclass
  {
    function AB(){}
    Object.setPrototypeOf(AB,ArrayBuffer);
    Object.setPrototypeOf(AB.prototype,ArrayBuffer.prototype);
    state.forged=capture(()=>Buffer.from(new AB()));
    state.forgedLegacy=capture(()=>Buffer(new AB()));
    state.forgedNew=capture(()=>new Buffer(new AB()));
  }

  // 9. Native getters / tampering
  {
    const ab=new ArrayBuffer(8);
    const buf=Buffer.from(ab);
    state.native={
      bufferGetter:Object.getOwnPropertyDescriptor(Buffer.prototype,"buffer")?.get instanceof Function,
      parentGetter:Object.getOwnPropertyDescriptor(Buffer.prototype,"parent")?.get instanceof Function,
      byteOffsetGetter:Object.getOwnPropertyDescriptor(Buffer.prototype,"byteOffset")?.get instanceof Function,
      arraybufferGetter:Object.getOwnPropertyDescriptor(Buffer.prototype,"__proto__"),
    };
    const abGetter=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,"byteLength");
    state.native.abByteLengthGetter=abGetter&&abGetter.get instanceof Function;

    state.native.forgedGetter=capture(()=>{
      const fake={
        [Symbol.toStringTag]:"ArrayBuffer",
      };
      Object.defineProperty(fake,"byteLength",{get(){return 4;}});
      return Buffer.from(fake);
    });

    state.native.overriddenBuffer=capture(()=>{
      const ab=new ArrayBuffer(4);
      const desc=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,"byteLength");
      return {desc:typeof desc.get};
    });

    // Forged ArrayBuffer via prototype with byteLength getter returning number
    const forged={};
    Object.setPrototypeOf(forged,ArrayBuffer.prototype);
    Object.defineProperty(forged,"byteLength",{get(){return 4;}});
    state.native.forgedProtoAb=capture(()=>Buffer.from(forged));

    // Proxy claiming ArrayBuffer target
    const realAb=new ArrayBuffer(4);
    const proxy=new Proxy(realAb,{
      get(target,prop,receiver){
        if(prop==="byteLength")return 4;
        return Reflect.get(target,prop,receiver);
      }
    });
    state.native.proxyAb=capture(()=>Buffer.from(proxy));

    // ArrayBuffer with Symbol.toStringTag forgery (plain object)
    const tagged={[Symbol.toStringTag]:"ArrayBuffer"};
    state.native.taggedObject=capture(()=>Buffer.from(tagged));
  }

  // Validators consume bytes of TypedArrays, never the values of their elements or a DataView.
  {
    const {isAscii,isUtf8}=process.getBuiltinModule("buffer");
    const check=input=>[capture(()=>isAscii(input)),capture(()=>isUtf8(input))];
    const bytes=Uint8Array.of(255,255,65,66,195,169);
    const dv=new DataView(bytes.buffer,2,2);
    const hidden=bytes.subarray(0,1);
    Object.defineProperty(hidden,"byteLength",{value:0});
    const result=state.validators={
      buffer:check(Buffer.from(bytes.buffer,2,2)),range:check(new Uint16Array(bytes.buffer,2,1)),
      multibyte:check(bytes.subarray(4)),hidden:check(hidden),view:check(dv),emptyView:check(new DataView(bytes.buffer,0,0)),
    };
    structuredClone(bytes.buffer,{transfer:[bytes.buffer]});
    result.detached=[bytes.buffer,bytes,dv].map(check);
  }

  // 10. Invalid cases: null/undefined/string/number/Symbol
  {
    state.invalid={
      null:capture(()=>Buffer.from(null)),
      undef:capture(()=>Buffer.from(undefined)),
      number:capture(()=>Buffer.from(5)),
      boolean:capture(()=>Buffer.from(true)),
      symbol:capture(()=>Buffer.from(Symbol("x"))),
      bigint:capture(()=>Buffer.from(1n)),
      arrayLikeNaN:capture(()=>Buffer.from({length:NaN})),
    };
    state.invalid.arrayLikeNaNLength=state.invalid.arrayLikeNaN.ok?state.invalid.arrayLikeNaN.value.length:null;
    state.invalid.plainObject=capture(()=>Buffer.from({}));
    state.invalid.functionArg=capture(()=>Buffer.from(function(){}));
  }

  // 11. ArrayBuffer view vs ArrayBuffer distinction
  {
    const ab=new ArrayBuffer(8);
    const view=new Uint8Array(ab,2,3);
    state.views={
      typedArray:capture(()=>Buffer.from(view)),
      dataView:capture(()=>Buffer.from(new DataView(ab,2,3))),
    };
    if(state.views.typedArray.ok){
      state.views.typedArrayBytes=Array.from(state.views.typedArray.value);
      state.views.typedArrayOffset=state.views.typedArray.value.byteOffset;
    }
  }

  // Empty parts are legal, but a detached part must not disappear between two live parts.
  {
    const {Blob,File}=process.getBuiltinModule("buffer");
    const bytes=Uint8Array.of(0,65,66,0);
    const view=new DataView(bytes.buffer,1,2);
    const sizes=part=>[()=>new Blob(["X",part,"Y"]),()=>new File(["X",part,"Y"],"test")].map(make=>{
      const r=capture(make);
      // The engine supplies the TypeError message for a detached backing store.
      return r.ok?r.value.size:[r.error.name,r.error.code];
    });
    state.blobParts={live:sizes(view),empty:sizes(bytes.subarray(2,2))};
    const moved=structuredClone(bytes.buffer,{transfer:[bytes.buffer]});
    state.blobParts.moved=sizes(moved);
    state.blobParts.detached=[bytes.buffer,bytes,view].map(sizes);
  }

  return state;
}

const payload=run();
const answer=JSON.stringify({status:"PASS",payload:JSON.stringify(payload)});
if(typeof cavettoEmit==="function"){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else{
  console.log("result="+answer);
}`;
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
  assert.equal(ref.sameIdentity,true);
  assert.equal(ref.protoConstructorIsBuffer,true);
  assert.equal(ref.forged.ok,false);
  assert.equal(ref.forged.error.code,"ERR_INVALID_ARG_TYPE");
  assert.equal(ref.forged.error.name,"TypeError");
  assert.equal(ref.boundsOffset.ok,false);
  assert.equal(ref.boundsOffset.error.code,"ERR_BUFFER_OUT_OF_BOUNDS");
  assert.equal(ref.boundsLength.error.code,"ERR_BUFFER_OUT_OF_BOUNDS");
  assert.equal(ref.legacyBoundsOffset.error.code,"ERR_BUFFER_OUT_OF_BOUNDS");
  assert.equal(ref.legacyBoundsLength.error.code,"ERR_BUFFER_OUT_OF_BOUNDS");
  for(const pair of [ref.validators.view,ref.validators.emptyView,ref.validators.detached[2]]){
    for(const r of pair)assert.equal(r.error.code,"ERR_INVALID_ARG_TYPE");
  }
  assert.equal(ref.fractions.infinity.ok,false);
  assert.equal(ref.fractions.infinity.error.code,"ERR_BUFFER_OUT_OF_BOUNDS");
  assert.equal(ref.lengths.infinity.ok,false);
  assert.equal(ref.lengths.infinity.error.code,"ERR_BUFFER_OUT_OF_BOUNDS");
  assert.deepEqual(ref.blobParts.live,[4,4]);
  assert.deepEqual(ref.blobParts.empty,[2,2]);
  assert.deepEqual(ref.blobParts.moved,[6,6]);
  for(const pair of ref.blobParts.detached)assert.deepEqual(pair,[["TypeError",null],["TypeError",null]]);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",forgedCode:ref.forged.error.code}));
}finally{rmSync(dir,{recursive:true,force:true})}
