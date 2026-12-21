// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";

const executable = process.argv[2];
if (!executable || process.versions.node !== "24.24.0") throw Error("Expected node_async and Node.js 24.24.0");
const dir = mkdtempSync(join(tmpdir(),"cavetto-vt-interop-"));
const probe = join(dir,"entry.cjs");
const script = String.raw`'use strict';

const util=process.getBuiltinModule('util');
function inspect(fn){
  try{return {status:'ok',value:fn()};}
  catch(e){return {status:'throw',name:e.name,code:e.code,message:e.message};}
}
const state={};
state.length={value:util.stripVTControlCharacters.length,name:util.stripVTControlCharacters.name};
state.noArgs=inspect(()=>util.stripVTControlCharacters());
state.undefinedArg=inspect(()=>util.stripVTControlCharacters(undefined));
state.nullArg=inspect(()=>util.stripVTControlCharacters(null));
state.numberArg=inspect(()=>util.stripVTControlCharacters(42));
state.objectArg=inspect(()=>util.stripVTControlCharacters({}));
state.arrayArg=inspect(()=>util.stripVTControlCharacters([]));
state.plain=util.stripVTControlCharacters('hello world');
state.empty=util.stripVTControlCharacters('');
state.bareEsc=util.stripVTControlCharacters('\u001b');
state.bareEscText=util.stripVTControlCharacters('a\u001bb');
state.doubleEsc=util.stripVTControlCharacters('\u001b\u001b');
state.escUpper=[];
for(let i=0x41;i<=0x5a;i++){
  const c=String.fromCharCode(i);
  state.escUpper.push({c,stripped:util.stripVTControlCharacters('\u001b'+c+'X')});
}
state.escLower=[];
for(let i=0x61;i<=0x7a;i++){
  const c=String.fromCharCode(i);
  state.escLower.push({c,stripped:util.stripVTControlCharacters('\u001b'+c+'X')});
}
state.csiSgr=util.stripVTControlCharacters('\u001b[31mred\u001b[0m');
state.csiSgrBold=util.stripVTControlCharacters('a\u001b[1;31mb\u001b[22;39mc');
state.csiColor256=util.stripVTControlCharacters('\u001b[38;5;196morange\u001b[0m');
state.csiColor256Bg=util.stripVTControlCharacters('\u001b[48;5;21mbg\u001b[m');
state.csiColor24b=util.stripVTControlCharacters('\u001b[38;2;255;0;128mrgb\u001b[0m');
state.csiColor24bBg=util.stripVTControlCharacters('\u001b[48;2;1;2;3mbg\u001b[0m');
state.oscTitle=util.stripVTControlCharacters('\u001b]0;my title\u0007after');
state.oscTitleSt=util.stripVTControlCharacters('\u001b]2;title\u001b\\after');
state.osc8=util.stripVTControlCharacters('\u001b]8;;https://example.com\u001b\\link\u001b]8;;\u001b\\');
state.osc8Params=util.stripVTControlCharacters('\u001b]8;id=1;https://example.com\u0007link\u001b]8;;\u0007');
state.mixed=util.stripVTControlCharacters('a\u001b[31mb\u001b]0;t\u0007c\u001b[38;5;1md\u001b[0me');
state.invalidCsi=util.stripVTControlCharacters('\u001b[zzzX');
state.incompleteCsi=util.stripVTControlCharacters('\u001b[31');
state.incompleteOsc=util.stripVTControlCharacters('\u001b]0;title');
state.escBracketOnly=util.stripVTControlCharacters('\u001b[');
state.escCloseBracket=util.stripVTControlCharacters('\u001b]');
state.escBackslash=util.stripVTControlCharacters('\u001b\\');
state.escDigit=util.stripVTControlCharacters('\u001b7');
state.escParen=util.stripVTControlCharacters('\u001b(B');
state.loneSt=util.stripVTControlCharacters('\u001b\\');
state.st=util.stripVTControlCharacters('\u001b\\rest');
state.bel=util.stripVTControlCharacters('\u0007');
state.control=util.stripVTControlCharacters('\u0001\u0002\u001f');
state.newlines=util.stripVTControlCharacters('a\u001b[31m\nb\u001b[0mc');
state.utf8=util.stripVTControlCharacters('\u001b[31mé\u001b[0m');
state.surrogate=util.stripVTControlCharacters('\u001b[31m\u{1f600}\u001b[0m');
state.sgrReset=util.stripVTControlCharacters('\u001b[m');
state.sgrMultiple=util.stripVTControlCharacters('\u001b[0;1;4;31;42mtext\u001b[0m');
state.cursorMove=util.stripVTControlCharacters('a\u001b[2Ab\u001b[1Bc\u001b[3Cd\u001b[1De');
state.eraseLine=util.stripVTControlCharacters('a\u001b[2Kb');
state.csiPrivate=util.stripVTControlCharacters('\u001b[?25lhidden\u001b[?25h');
state.oscNested=util.stripVTControlCharacters('\u001b]0;a\u001b]0;b\u0007c');
state.oscMax=util.stripVTControlCharacters('\u001b]0;' + 'x'.repeat(1000) + '\u0007');
state.oscLong=util.stripVTControlCharacters('\u001b]0;' + 'x'.repeat(100) + '\u0007');
state.csiLong=util.stripVTControlCharacters('\u001b[' + '1;'.repeat(200) + '0mtext');
state.repeatedEsc=util.stripVTControlCharacters('\u001b'.repeat(10) + 'x');
state.escThenText=util.stripVTControlCharacters('\u001btext');
state.escCsiEsc=util.stripVTControlCharacters('\u001b\u001b[31mtext\u001b[0m');
state.stInsideOsc=util.stripVTControlCharacters('\u001b]0;title\u001b\\text');
state.belInsideCsi=util.stripVTControlCharacters('\u001b[31\u0007mtext');

const answer=JSON.stringify({status:'PASS',payload:JSON.stringify(state)});
if(typeof cavettoEmit==='function'){
  cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"text","",answer],["insert",1,2,null]]));
}else console.log("result="+answer);
`;
function run(cmd:string,args:string[],cwd:string) {
  const r=spawnSync(cmd,args,{cwd,encoding:"utf8",timeout:15000,
    env:{...process.env,NODE_OPTIONS:"",BENCH_DENY:"1",BENCH_APP_FILES:"1"}});
  const line=r.stdout?.match(/^result=(\{[^\r\n]*\})$/m)?.[1];
  assert.ok(r.status===0 && line,r.error?.message??(r.stdout+r.stderr).slice(0,1200));
  return JSON.parse(JSON.parse(line).payload);
}
try{
  writeFileSync(probe,script);
  const ref=run(process.execPath,[probe],dir);
  const actual=run(resolve(executable),[join(import.meta.dirname,"dist/bootstrap.js"),probe,join(dir,"app")],dir);
  assert.deepEqual(actual,ref);
  console.log(JSON.stringify({status:"PASS",cases:Object.keys(actual).length}));
}finally{rmSync(dir,{recursive:true,force:true})}
