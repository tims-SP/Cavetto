// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable=process.argv[2];
if(!executable||process.versions.node!=="24.24.0")throw Error("Expected node_async executable");
const dir=mkdtempSync(join(tmpdir(),"cavetto-url-convert-interop-"));
const probe=join(dir,"entry.cjs");
const script=String.raw`'use strict';
const state={};
const urlMod=process.getBuiltinModule('url');
const {fileURLToPathBuffer,fileURLToPath,pathToFileURL,urlToHttpOptions}=urlMod;
const errShape=e=>({name:e?.name??null,code:e?.code??null,input:e?.input?.href});
const capture=f=>{try{return {ok:true,value:f()};}catch(e){return {ok:false,error:errShape(e)};}};
const bufShape=b=>{
  if(b==null)return b===null?'null':undefined;
  if(typeof b==='string')return {kind:'string',value:b};
  if(Array.isArray(b))return {kind:'array',items:b};
  if(typeof b==='object'&&typeof b.length==='number'&&typeof b[0]==='number'){
    const arr=[];
    for(let i=0;i<b.length;i++)arr.push(b[i]);
    return {kind:'buffer',bytes:arr};
  }
  return {kind:typeof b};
};
const hasBuf=v=>typeof v==='object'&&v!==null&&typeof v.length==='number';
const shapeValue=v=>{
  if(v===undefined)return {kind:'undefined'};
  if(v===null)return {kind:'null'};
  if(hasBuf(v))return bufShape(v);
  if(typeof v==='string')return {kind:'string',value:v};
  if(typeof v==='number')return {kind:'number',value:Number.isFinite(v)?v:String(v)};
  if(typeof v==='boolean')return {kind:'boolean',value:v};
  if(typeof v==='bigint')return {kind:'bigint',value:String(v)};
  if(typeof v==='symbol')return {kind:'symbol'};
  if(typeof v==='function')return {kind:'function'};
  if(typeof v==='object')return {kind:'object',keys:Object.keys(v).sort().map(k=>({k,v:shapeValue(v[k])}))};
  return {kind:typeof v};
};
const pathShape=p=>{
  if(typeof p==='string')return {kind:'string',value:p};
  if(hasBuf(p))return bufShape(p);
  return shapeValue(p);
};

state.fileURLToPathBuffer={
  simple:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/a.txt'),{windows:false}))),
  bufferOption:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/a.txt'),{windows:false}))),
  percentFF:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/%FF.txt'),{windows:false}))),
  percentZZ:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/%ZZ.txt'),{windows:false}))),
  percent00:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/%00.txt'),{windows:false}))),
  percent2f:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/%2f.txt'),{windows:false}))),
  percent5CPosix:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/%5C.txt'),{windows:false}))),
  percent5CWin:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///C:/tmp/%5C.txt'),{windows:true}))),
  unicode:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/%E2%98%83.txt'),{windows:false}))),
  unicodeUncWin:capture(()=>pathShape(fileURLToPathBuffer(new URL('file://server/share/dir/%E2%98%83.txt'),{windows:true}))),
  unicodeUncPosix:capture(()=>pathShape(fileURLToPathBuffer(new URL('file://server/share/dir/%E2%98%83.txt'),{windows:false}))),
  windowsDrive:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///C:/Users/Test/a.txt'),{windows:true}))),
  windowsDriveLower:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///c:/users/test/a.txt'),{windows:true}))),
  posixPath:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///Users/test/a.txt'),{windows:false}))),
  hostInPosix:capture(()=>pathShape(fileURLToPathBuffer(new URL('file://example.com/tmp/a'),{windows:false}))),
  quotelessSpace:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:///tmp/a b'),{windows:false}))),
  relative:capture(()=>pathShape(fileURLToPathBuffer(new URL('file:a.txt'),{windows:false}))),
};

state.fileURLToPathString={
  throwsPercentFF:capture(()=>fileURLToPath(new URL('file:///tmp/%FF.txt'),{windows:false})),
  throwsPercentZZ:capture(()=>fileURLToPath(new URL('file:///tmp/%ZZ.txt'),{windows:false})),
  throwsPercent00:capture(()=>fileURLToPath(new URL('file:///tmp/%00.txt'),{windows:false})),
  throwsPercent2f:capture(()=>fileURLToPath(new URL('file:///tmp/%2f.txt'),{windows:false})),
  throwsPercent5CPosix:capture(()=>fileURLToPath(new URL('file:///tmp/%5C.txt'),{windows:false})),
  throwsPercent5CWin:capture(()=>fileURLToPath(new URL('file:///C:/tmp/%5C.txt'),{windows:true})),
  throwsUnicodeUncWin:capture(()=>fileURLToPath(new URL('file://server/share/dir/%E2%98%83.txt'),{windows:true})),
  throwsHostPosix:capture(()=>fileURLToPath(new URL('file://example.com/tmp/a'),{windows:false})),
  okSimple:capture(()=>fileURLToPath(new URL('file:///tmp/a.txt'),{windows:false})),
  okWindowsDrive:capture(()=>fileURLToPath(new URL('file:///C:/Users/Test/a.txt'),{windows:true})),
  okWindowsDriveLower:capture(()=>fileURLToPath(new URL('file:///c:/users/test/a.txt'),{windows:true})),
  okUnicode:capture(()=>fileURLToPath(new URL('file:///tmp/%E2%98%83.txt'),{windows:false})),
  okWindowsUnc:capture(()=>fileURLToPath(new URL('file://server/share/dir/a.txt'),{windows:true})),
  okPosixUncPath:capture(()=>fileURLToPath(new URL('file://server/share/dir/a.txt'),{windows:false})),
};

state.fileURLToPathOptions={
  nullOptions:capture(()=>fileURLToPath(new URL('file:///tmp/a.txt'),null)),
  undefinedOptions:capture(()=>fileURLToPath(new URL('file:///tmp/a.txt'),undefined)),
  windowsOptionString:capture(()=>fileURLToPath(new URL('file:///C:/a/b'),{windows:true})),
  bufferFalse:capture(()=>pathShape(fileURLToPath(new URL('file:///tmp/a.txt'),{windows:false,buffer:false}))),
  inputHref:capture(()=>fileURLToPath({href:'file:///tmp/a.txt',protocol:'file:'})),
  inputHrefWindows:capture(()=>fileURLToPath({href:'file:///C:/a/b',protocol:'file:'},{windows:true})),
};

state.pathToFileURL={
  posixPath:capture(()=>pathToFileURL('/tmp/a.txt',{windows:false}).href),
  posixTrailingSlash:capture(()=>pathToFileURL('/tmp/dir/',{windows:false}).href),
  posixNoTrailingSlash:capture(()=>pathToFileURL('/tmp/dir',{windows:false}).href),
  posixCasing:capture(()=>pathToFileURL('/Tmp/ABC.TXT',{windows:false}).href),
  windowsDrive:capture(()=>pathToFileURL('C:\\Users\\Test\\a.txt',{windows:true}).href),
  windowsDriveLower:capture(()=>pathToFileURL('c:\\users\\test\\a.txt',{windows:true}).href),
  windowsDriveSlash:capture(()=>pathToFileURL('C:/Users/Test/a.txt',{windows:true}).href),
  windowsTrailingSlash:capture(()=>pathToFileURL('C:\\Users\\Test\\',{windows:true}).href),
  windowsUnc:capture(()=>pathToFileURL('\\\\server\\share\\dir\\a.txt',{windows:true}).href),
  windowsUncTrailing:capture(()=>pathToFileURL('\\\\server\\share\\dir\\',{windows:true}).href),
  windowsUncUnicode:capture(()=>pathToFileURL('\\\\server\\share\\dir\\☃.txt',{windows:true}).href),
  windowsUncDevice:capture(()=>pathToFileURL('\\\\?\\UNC\\server\\share\\a',{windows:true}).href),
  windowsLowerUnc:capture(()=>pathToFileURL('\\\\Server\\Share\\Dir\\A.txt',{windows:true}).href),
  posixUncPath:capture(()=>pathToFileURL('\\\\server\\share\\dir\\a.txt',{windows:false}).href),
  relativePath:capture(()=>pathToFileURL('a.txt',{windows:false}).href),
  unresolvedPosix:capture(()=>pathToFileURL('a.txt',{windows:false}).href),
  nullOptions:capture(()=>pathToFileURL('/tmp/a.txt',null).href),
  undefinedOptions:capture(()=>pathToFileURL('/tmp/a.txt',undefined).href),
  percentLiteral:capture(()=>pathToFileURL('/tmp/a%20b.txt',{windows:false}).href),
  hashLiteral:capture(()=>pathToFileURL('/tmp/a#b.txt',{windows:false}).href),
  queryLiteral:capture(()=>pathToFileURL('/tmp/a?b.txt',{windows:false}).href),
  spaces:capture(()=>pathToFileURL('/tmp/a b.txt',{windows:false}).href),
  unicode:capture(()=>pathToFileURL('/tmp/☃.txt',{windows:false}).href),
  trailingSlashPosix:capture(()=>pathToFileURL('/tmp/a.txt/',{windows:false}).href),
  nonString:capture(()=>pathToFileURL(123)),
};

state.urlToHttpOptions={
  basic:capture(()=>{
    const o=urlToHttpOptions(new URL('http://user:p%40ss@example.com:8080/a/b?q=1#frag'));
    return {keys:Object.keys(o).sort(),proto:o.protocol,hostname:o.hostname,host:o.host,port:o.port,path:o.path,auth:o.auth,hash:o.hash,search:o.search,pathname:o.pathname,href:o.href,username:o.username,password:o.password};
  }),
  noPort:capture(()=>{
    const o=urlToHttpOptions(new URL('http://example.com/a'));
    return {port:o.port,host:o.host,hostname:o.hostname,auth:o.auth,keys:Object.keys(o).sort()};
  }),
  defaultPortExplicit:capture(()=>{
    const o=urlToHttpOptions(new URL('http://example.com:80/a'));
    return {port:o.port,host:o.host,hostname:o.hostname};
  }),
  defaultPortHttpsExplicit:capture(()=>{
    const o=urlToHttpOptions(new URL('https://example.com:443/a'));
    return {port:o.port,host:o.host,hostname:o.hostname};
  }),
  customPort:capture(()=>{
    const o=urlToHttpOptions(new URL('https://example.com:8443/a'));
    return {port:o.port,host:o.host,hostname:o.hostname};
  }),
  decodedAuth:capture(()=>{
    const o=urlToHttpOptions(new URL('http://us%20er:p%40%3Ass%2Fword@example.com/a'));
    return {auth:o.auth,username:o.username,password:o.password,keys:Object.keys(o).sort()};
  }),
  onlyUser:capture(()=>{
    const o=urlToHttpOptions(new URL('http://user@example.com/a'));
    return {auth:o.auth,username:o.username,password:o.password};
  }),
  onlyPass:capture(()=>{
    const o=urlToHttpOptions(new URL('http://:pass@example.com/a'));
    return {auth:o.auth,username:o.username,password:o.password};
  }),
  colonInPass:capture(()=>{
    const o=urlToHttpOptions(new URL('http://user:a:b@example.com/a'));
    return {auth:o.auth,username:o.username,password:o.password};
  }),
  customOwnProps:capture(()=>{
    const u=new URL('http://example.com/a');
    u.customProp='hello';
    u.another=42;
    const o=urlToHttpOptions(u);
    return {keys:Object.keys(o).sort(),customProp:o.customProp,another:o.another};
  }),
  urlIsInstance:capture(()=>{
    const u=new URL('http://example.com/a');
    const o=urlToHttpOptions(u);
    return {proto:Object.getPrototypeOf(o)===Object.prototype,notSame:o!==u};
  }),
  ipv6:capture(()=>{
    const o=urlToHttpOptions(new URL('http://[::1]:8080/a'));
    return {hostname:o.hostname,host:o.host,port:o.port,path:o.path};
  }),
  emptyPath:capture(()=>{
    const o=urlToHttpOptions(new URL('http://example.com'));
    return {path:o.path,pathname:o.pathname,search:o.search};
  }),
  queryOnly:capture(()=>{
    const o=urlToHttpOptions(new URL('http://example.com?x=1'));
    return {path:o.path,pathname:o.pathname,search:o.search};
  }),
  wsProtocol:capture(()=>{
    const o=urlToHttpOptions(new URL('ws://example.com:8080/chat'));
    return {protocol:o.protocol,port:o.port,path:o.path};
  }),
  fileProtocol:capture(()=>{
    const o=urlToHttpOptions(new URL('file:///tmp/a.txt'));
    return {protocol:o.protocol,hostname:o.hostname,path:o.path,keys:Object.keys(o).sort()};
  }),
  nonUrl:capture(()=>{
    const o=urlToHttpOptions({href:'http://example.com/a',protocol:'http:',hostname:'example.com',host:'example.com',pathname:'/a',search:'',hash:'',port:'',username:'',password:''});
    return {keys:Object.keys(o).sort(),hostname:o.hostname,path:o.path};
  }),
  nullArg:capture(()=>urlToHttpOptions(null)),
  undefinedArg:capture(()=>urlToHttpOptions(undefined)),
  stringArg:capture(()=>{
    const o=urlToHttpOptions('http://example.com/a');
    return {keys:Object.keys(o).sort()};
  }),
};

state.errors={
  fileURLToPathNonUrl:capture(()=>fileURLToPath('file:///tmp/a.txt',{windows:false})),
  fileURLToPathBadProtocol:capture(()=>fileURLToPath(new URL('http://example.com/a'),{windows:false})),
  fileURLToPathHttpNonFile:capture(()=>fileURLToPath(new URL('https://example.com/a'),{windows:false})),
  pathToFileURLNull:capture(()=>pathToFileURL(null,{windows:false})),
};

function finish(){
  const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
  if(typeof cavettoEmit==='function'){
    cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
  }else console.log("result="+answer);
}
finish();`;
function run(cmd:string,args:string[],cwd:string){
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{.*\})$/m)?.[1];
  assert.ok(r.status===0&&line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  // Match Rune’s virtual working directory for relative conversions.
  const ref=run(process.execPath,[probe],"/");
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
