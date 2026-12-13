// Node source files are bundled unchanged. The deterministic sample is
// stratified by module, with additional explicitly named API-focused cases.
// Node executes the original file and original common harness separately.
const fs=require('node:fs'),path=require('node:path'),os=require('node:os'),cp=require('node:child_process'),esbuild=require('esbuild');
const {base,app}=require('./build.cjs');
const [checkout,exe,out]=process.argv.slice(2).map(x=>path.resolve(x));
const here=__dirname,root=path.join(checkout,'test','parallel');
const groups=['http','https','fs','dns','zlib'];
const inventory={},cjsInventory={};const selected=new Set();
const risky=/16gb|memory|huge|large|stress|flood|stack-overflow|benchmark|dos|many-|spawn/i;
for(const group of groups){
 const all=fs.readdirSync(root).filter(n=>n.startsWith('test-'+group+'-')).sort();
 inventory[group]=all;const files=all.filter(n=>n.endsWith('.js'));cjsInventory[group]=files;
 const safe=files.filter(n=>!risky.test(n));
 for(let i=0;i<8;i++)selected.add(safe[Math.floor(i*(safe.length-1)/7)]);
}
for(const name of [
 'test-http-methods.js','test-http-get-raw-header-names.js','test-http-client-headers-array.js','test-http-status-code.js',
 'test-https-client-reject.js','test-fs-readfile-empty.js','test-fs-promises-readfile-empty.js',
 'test-fs-mkdir-rmdir.js','test-fs-promises-writefile.js','test-fs-readdir.js','test-fs-rename-type-check.js',
 'test-dns-lookup.js','test-dns-promises-exists.js','test-dns-default-order-verbatim.js',
 'test-zlib-create-raw.js','test-zlib-deflate-constructors.js','test-zlib-zero-byte.js','test-zlib-unzip-one-byte-chunks.js'
])if(fs.existsSync(path.join(root,name)))selected.add(name);
fs.mkdirSync(out,{recursive:true});const dataRoot=fs.mkdtempSync(path.join(os.tmpdir(),'official-core-'));
const shimPath=path.join(here,'official-common.cjs');
const fixtureDir=path.join(checkout,'test','fixtures');
const actual=cp.execFileSync('git',['-C',checkout,'rev-parse','HEAD'],{encoding:'utf8'}).trim();
const expected='5ce7963b998f5e944b6f18def1dbe23e7e2e164d';
if(actual!==expected)throw Error('unexpected Node source revision: '+actual);
const report={node_source:actual,node_version:process.version,inventory,cjsInventory,selected:[...selected].sort(),sampling:'8 evenly spaced filenames per module excluding resource-intensive patterns, plus predeclared API-focused tests. Only CommonJS .js source files sampled; ESM and other files remain unverified.',results:[]};
function run(command,args,env,timeout){const r=cp.spawnSync(command,args,{encoding:'utf8',timeout,env:{...process.env,...env},maxBuffer:8*1024*1024});return {status:r.status,signal:r.signal,error:r.error?.code,output:(r.stdout||'')+'\n'+(r.stderr||'')};}
(async()=>{
 for(const name of report.selected){
  const source=path.join(root,name);const target=path.join(out,name+'.bundle.js');
  const fixtures={};
  const sourceText=fs.readFileSync(source,'utf8');
  for(const match of sourceText.matchAll(/fixtures\.path\(['"]([^'"]+)['"]\)/g)){
   const f=path.resolve(fixtureDir,match[1]);
   if(!f.startsWith(fixtureDir+path.sep)||!fs.existsSync(f)||!fs.statSync(f).isFile()||fs.statSync(f).size>1024*1024)continue;
   fixtures[match[1]]=fs.readFileSync(f).toString('base64');
  }
  const node=run(process.execPath,[source],{NODE_TEST_DIR:dataRoot},4000);
  let core;
  const harness={name:'official-common-adapter',setup(b){
    b.onResolve({filter:/^(\.\.\/common)(\/.*)?$/},args=>({path:args.path,namespace:'common'}));
    b.onLoad({filter:/.*/,namespace:'common'},args=>{
     if(args.path==='../common')return {contents:'module.exports=require('+JSON.stringify(shimPath)+').common',resolveDir:here};
     if(args.path==='../common/tmpdir')return {contents:`const fs=require('fs'),path=require('path');let refreshed=false;const root='/official-tmp';module.exports={path:root,resolve:(...parts)=>path.resolve(root,...parts),refresh(){if(refreshed)throw Object.assign(Error('repeat tmpdir refresh unsupported'),{code:'HARNESS_UNSUPPORTED'});refreshed=true;fs.mkdirSync(root,{recursive:true})}}`,resolveDir:here};
     if(args.path==='../common/fixtures')return {contents:`const path=require('path');module.exports={path:(...s)=>path.join('/official-fixtures',...s)}`,resolveDir:here};
     return {contents:'throw Object.assign(Error('+JSON.stringify('unsupported '+args.path)+'),{code:"HARNESS_UNSUPPORTED"})',resolveDir:here};
    });
  }};
  try{
   await esbuild.build({...base,stdin:{contents:`const h=require(${JSON.stringify(shimPath)});try{h.init(${JSON.stringify(fixtures)});require(${JSON.stringify(source)});h.bodyDone()}catch(e){h.fail(e)}`,resolveDir:here},outfile:target,plugins:[harness,app],logLevel:'silent'});
   const r=run(exe,[path.join(here,'dist/bootstrap.js'),target,path.join(dataRoot,name)],{BENCH_DENY:'1',BENCH_APP_FILES:'1',BENCH_DNS_HOSTS:'localhost',BENCH_TEST_PLATFORM:process.platform},4000);
   const item=r.output.match(/^result=(\{.*\})$/m);
   let result;try{result=item?JSON.parse(item[1]):null}catch{}
   core={status:r.status,verdict:result?.verdict==='PASS'&&r.status!==0?'FAIL_RESOURCE':result?.verdict||(r.error==='ETIMEDOUT'?'TIMEOUT':'FAIL'),output:r.output.slice(-2000)};
  }catch(e){core={verdict:'BUNDLE_UNSUPPORTED',output:String(e).slice(0,2000)}}
  const nodeVerdict=node.error==='ETIMEDOUT'?'TIMEOUT':node.status===0?(/\bSKIP\b/i.test(node.output)?'SKIP':'PASS'):'FAIL';
  report.results.push({name,node:{verdict:nodeVerdict,output:node.output.slice(-600)},core});
  fs.writeFileSync(path.join(out,'report.json'),JSON.stringify(report,null,2)+'\n');
  fs.rmSync(target,{force:true});
  console.log(name,nodeVerdict,core.verdict);
 }
 const summary={};for(const r of report.results){const g=r.name.split('-')[1];summary[g]||={sample:0,nodePass:0,corePass:0,pairedPass:0};const s=summary[g];s.sample++;if(r.node.verdict==='PASS')s.nodePass++;if(r.core.verdict==='PASS')s.corePass++;if(r.node.verdict==='PASS'&&r.core.verdict==='PASS')s.pairedPass++;}
 console.log('SUMMARY',JSON.stringify(summary));report.summary=summary;
 fs.writeFileSync(path.join(out,'report.json'),JSON.stringify(report,null,2)+'\n');
 fs.rmSync(dataRoot,{recursive:true,force:true});
})().catch(e=>{console.error(e);process.exitCode=1});
