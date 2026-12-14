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
const baselineSelection=[...selected].sort();
const additional=[
  'test-fs-close-errors.js','test-fs-close.js','test-fs-fsync.js','test-fs-open-flags.js','test-fs-open-numeric-flags.js','test-fs-open.js',
  'test-fs-promises-file-handle-close.js','test-fs-promises-file-handle-read.js','test-fs-promises-file-handle-write.js','test-fs-promises-file-handle-truncate.js',
  'test-fs-read-stream-fd-leak.js','test-fs-read-stream-pos.js','test-fs-write-stream-close-without-callback.js','test-fs-readv-sync.js','test-fs-writev-promises.js',
  'test-zlib-maxOutputLength.js'
];
for(const name of additional){if(!fs.existsSync(path.join(root,name)))throw Error('missing targeted source '+name);selected.add(name);}
const extendedSelection=[...selected].filter(n=>!baselineSelection.includes(n)).sort();
// Predeclared R5 cohort; keep the previous two denominators unchanged.
const r5Selection=['test-http-listening.js','test-http-bind-twice.js','test-http-server-response-standalone.js','test-http-server-timeouts-validation.js','test-http-outgoing-message-inheritance.js','test-http-server-async-dispose.js','test-https-argument-of-creating.js','test-https-server-headers-timeout.js'];
for(const name of r5Selection){if(!fs.existsSync(path.join(root,name))||selected.has(name))throw Error('invalid R5 cohort '+name);selected.add(name)}
const r6Selection=[
 'test-crypto-hash.js','test-crypto-hash-stream-pipe.js','test-crypto-hash-stream-error.js','test-crypto-hmac.js','test-crypto-pbkdf2.js','test-crypto-hkdf.js','test-crypto-random.js','test-crypto-randomuuid.js','test-crypto-randomfill-properties.js','test-crypto-randomfillsync-regression.js',
 'test-async-local-storage-bind.js','test-async-local-storage-contexts.js','test-async-local-storage-deep-stack.js','test-async-local-storage-enter-with.js','test-async-local-storage-exit-does-not-leak.js','test-async-local-storage-http-agent.js','test-async-local-storage-http-multiclients.js','test-async-local-storage-http-parser-leak.js','test-async-local-storage-isolation.js','test-async-local-storage-run-scope.js','test-async-local-storage-snapshot.js','test-async-local-storage-weak-asyncwrap-leak.js'
];
for(const name of r6Selection){if(!fs.existsSync(path.join(root,name))||selected.has(name))throw Error('invalid R6 cohort '+name);selected.add(name)}
// R7 predeclared asymmetric operation, key encoding and WebCrypto cohorts.
const r7Selection=[
 'test-crypto-sign-verify.js','test-crypto-async-sign-verify.js','test-crypto-key-objects.js','test-crypto-key-objects-ec-jwk-private.js','test-crypto-rsa-pkcs1-public-key.js','test-crypto-rsa-pss-default-salt-length.js','test-crypto-keygen-eddsa.js','test-crypto-keygen-async-rsa.js',
 'test-webcrypto-sign-verify-rsa.js','test-webcrypto-sign-verify-ecdsa.js','test-webcrypto-sign-verify-eddsa.js','test-webcrypto-export-import-rsa.js','test-webcrypto-ec-pkcs8-public-key.js','test-webcrypto-key-ops-duplicates.js'
];
for(const name of r7Selection){if(!fs.existsSync(path.join(root,name))||selected.has(name))throw Error('invalid R7 cohort '+name);selected.add(name)}
// R8.1 predeclared symmetric-mode/stream/AEAD validation cohort.
const r81Selection=[
 'test-crypto-cipheriv-decipheriv.js','test-crypto-padding.js','test-crypto-padding-aes256.js','test-crypto-cipherbase-options-fast-path.js',
 'test-crypto-gcm-explicit-short-tag.js','test-crypto-gcm-implicit-short-tag.js','test-crypto-getcipherinfo.js','test-crypto-cipheriv-xts.js',
 'test-webcrypto-encrypt-decrypt-aes.js','test-webcrypto-encrypt-decrypt-chacha20-poly1305.js','test-webcrypto-aes-gcm-iv-length.js','test-crypto-webcrypto-aes-decrypt-tag-too-small.js'
];
for(const name of r81Selection){if(!fs.existsSync(path.join(root,name))||selected.has(name))throw Error('invalid R8.1 cohort '+name);selected.add(name)}
for(const group of ['crypto','webcrypto','async-local-storage','async-hooks']){inventory[group]=fs.readdirSync(root).filter(n=>n.startsWith('test-'+group+'-')).sort();cjsInventory[group]=inventory[group].filter(n=>n.endsWith('.js'))}
fs.mkdirSync(out,{recursive:true});const dataRoot=fs.mkdtempSync(path.join(os.tmpdir(),'official-core-'));
const shimPath=path.join(here,'official-common.cjs');
const fixtureDir=path.join(checkout,'test','fixtures');
const actual=cp.execFileSync('git',['-C',checkout,'rev-parse','HEAD'],{encoding:'utf8'}).trim();
const expected='5ce7963b998f5e944b6f18def1dbe23e7e2e164d';
if(actual!==expected)throw Error('unexpected Node source revision: '+actual);
// Isolate the original test tree from Cavetto's parent package.json type=module.
// Do not rewrite the official test files or modify their assertions.
const referenceRoot=fs.mkdtempSync(path.join(os.tmpdir(),'official-node-reference-'));
fs.cpSync(path.join(checkout,'test'),path.join(referenceRoot,'test'),{recursive:true,verbatimSymlinks:true});
const referenceParallel=path.join(referenceRoot,'test','parallel');

const report={node_source:actual,node_version:process.version,inventory,cjsInventory,baseline_selected:baselineSelection,extended_selected:extendedSelection,r5_selected:r5Selection,r6_selected:r6Selection,r7_selected:r7Selection,r81_selected:r81Selection,selected:[...selected].sort(),sampling:'8 evenly spaced filenames per module excluding resource-intensive patterns, plus predeclared API-focused tests. Only CommonJS .js source files sampled; ESM and other files remain unverified.',results:[]};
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
  // Some crypto tests load dynamically named key fixtures. Stage the
  // original, bounded key fixture directory for the new cohort.
  if(r7Selection.includes(name)){
   let total=0;
   for(const leaf of fs.readdirSync(path.join(fixtureDir,'keys'))){
    const f=path.join(fixtureDir,'keys',leaf),st=fs.lstatSync(f);
    if(!st.isFile()||st.size>1024*1024)continue;
    total+=st.size;if(total>2*1024*1024)throw Error('official key fixture budget');
    fixtures['keys/'+leaf]=fs.readFileSync(f).toString('base64');
   }
  }
  const reference=path.join(referenceParallel,name);
  if(!fs.readFileSync(reference).equals(fs.readFileSync(source)))throw Error('official source copy mismatch '+name);
  const flags=[...sourceText.matchAll(/^\/\/ Flags:\s*(.*)$/gm)].flatMap(m=>m[1].trim().split(/\s+/));
  const allowedFlags=new Set(['--expose-internals','--expose-gc','--no-warnings','--no-deprecation','--pending-deprecation','--unhandled-rejections=strict','--dns-result-order=ipv4first','--dns-result-order=ipv6first','--dns-result-order=verbatim']);
  const badFlag=flags.find(f=>!allowedFlags.has(f));
  const node=badFlag?{status:null,error:'REFERENCE_FLAG_UNSUPPORTED',output:'unsupported Node test flag '+badFlag}:run(process.execPath,[...flags,reference],{NODE_TEST_DIR:dataRoot},4000);
  let core;
  const harness={name:'official-common-adapter',setup(b){
    b.onResolve({filter:/^(\.\.\/common)(\/.*)?$/},args=>({path:args.path,namespace:'common'}));
    b.onLoad({filter:/.*/,namespace:'common'},args=>{
     if(args.path==='../common')return {contents:'module.exports=require('+JSON.stringify(shimPath)+').common',resolveDir:here};
     if(args.path==='../common/tmpdir')return {contents:`const fs=require('fs'),path=require('path');let refreshed=false;const root='/official-tmp';module.exports={path:root,resolve:(...parts)=>path.resolve(root,...parts),refresh(){if(refreshed)throw Object.assign(Error('repeat tmpdir refresh unsupported'),{code:'HARNESS_UNSUPPORTED'});refreshed=true;fs.mkdirSync(root,{recursive:true})}}`,resolveDir:here};
     // Actual provider facts, not forged OpenSSL version or warning results.
     // Cavetto uses ring/RustCrypto (or explicit AWS-LC for TLS), not OpenSSL,
     // and no FIPS validation is configured.
     if(args.path==='../common/crypto')return {contents:'module.exports={hasOpenSSL:()=>false,hasOpenSSL3:false,isBoringSSL:false,hasFIPS:()=>false};',resolveDir:here};
     if(args.path==='../common/fixtures')return {contents:`const path=require('path');const fs=require('fs'),root='/official-fixtures';const p=(...s)=>path.join(root,...s);module.exports={path:p,fixturesDir:root,readKey:(n,e)=>fs.readFileSync(p('keys',n),e),readKeys:(e,...n)=>n.map(v=>fs.readFileSync(p('keys',v),e)),readSync:(n,e)=>fs.readFileSync(p(...(Array.isArray(n)?n:[n])),e)}`,resolveDir:here};
     return {contents:'throw Object.assign(Error('+JSON.stringify('unsupported '+args.path)+'),{code:"HARNESS_UNSUPPORTED"})',resolveDir:here};
    });
  }};
  try{
   await esbuild.build({...base,stdin:{contents:`const h=require(${JSON.stringify(shimPath)});try{h.init(${JSON.stringify(fixtures)},${JSON.stringify(name)},${JSON.stringify(fs.readFileSync(source).toString('base64'))});require(${JSON.stringify(source)});h.bodyDone()}catch(e){h.fail(e)}`,resolveDir:here},outfile:target,define:{__filename:JSON.stringify('/official-source/'+name),__dirname:JSON.stringify('/official-source')},plugins:[harness,app],logLevel:'silent'});
   const r=run(exe,[path.join(here,'dist/bootstrap.js'),target,path.join(dataRoot,name)],{BENCH_DENY:'1',BENCH_OFFICIAL_LISTEN:(r5Selection.includes(name)||name.startsWith('test-async-local-storage-http'))?'1':'0',BENCH_APP_FILES:'1',BENCH_DNS_HOSTS:'localhost',BENCH_TEST_PLATFORM:process.platform},4000);
   const item=r.output.match(/^result=(\{.*\})$/m);
   let result;try{result=item?JSON.parse(item[1]):null}catch{}
   core={status:r.status,verdict:result?.verdict==='PASS'&&r.status!==0?'FAIL_RESOURCE':result?.verdict||(r.error==='ETIMEDOUT'?'TIMEOUT':'FAIL'),result,output:r.output.slice(-2000)};
  }catch(e){core={verdict:'BUNDLE_UNSUPPORTED',output:String(e).slice(0,2000)}}
  const nodeVerdict=node.error==='REFERENCE_FLAG_UNSUPPORTED'?'REFERENCE_FLAG_UNSUPPORTED':node.error==='ETIMEDOUT'?'TIMEOUT':node.status===0?(/\bSKIP\b/i.test(node.output)?'SKIP':'PASS'):'FAIL';
  report.results.push({name,cohort:baselineSelection.includes(name)?'baseline':r5Selection.includes(name)?'r5':r6Selection.includes(name)?'r6':r7Selection.includes(name)?'r7':r81Selection.includes(name)?'r81':'extended',node_flags:flags,node:{verdict:nodeVerdict,output:node.output.slice(-600)},core});
  fs.writeFileSync(path.join(out,'report.json'),JSON.stringify(report,null,2)+'\n');
  fs.rmSync(target,{force:true});
  console.log(name,nodeVerdict,core.verdict);
 }
 function summarize(rows){const summary={};for(const r of rows){const g=r.name.startsWith('test-async-local-storage-')?'async-local-storage':r.name.split('-')[1];summary[g]||={sample:0,nodePass:0,corePass:0,pairedPass:0};const s=summary[g];s.sample++;if(r.node.verdict==='PASS')s.nodePass++;if(r.core.verdict==='PASS')s.corePass++;if(r.node.verdict==='PASS'&&r.core.verdict==='PASS')s.pairedPass++;}return summary}
 report.summary=summarize(report.results.filter(r=>r.cohort==='baseline'));
 report.extended_summary=summarize(report.results.filter(r=>r.cohort==='extended'));
 report.r5_summary=summarize(report.results.filter(r=>r.cohort==='r5'));
 report.r6_summary=summarize(report.results.filter(r=>r.cohort==='r6'));
 report.r7_summary=summarize(report.results.filter(r=>r.cohort==='r7'));
 report.r81_summary=summarize(report.results.filter(r=>r.cohort==='r81'));
 console.log('SUMMARY',JSON.stringify(report.summary));console.log('EXTENDED_SUMMARY',JSON.stringify(report.extended_summary));console.log('R5_SUMMARY',JSON.stringify(report.r5_summary));console.log('R6_SUMMARY',JSON.stringify(report.r6_summary));console.log('R7_SUMMARY',JSON.stringify(report.r7_summary));console.log('R81_SUMMARY',JSON.stringify(report.r81_summary));
 fs.writeFileSync(path.join(out,'report.json'),JSON.stringify(report,null,2)+'\n');
 fs.rmSync(dataRoot,{recursive:true,force:true});
 fs.rmSync(referenceRoot,{recursive:true,force:true});
 if(report.results.filter(r=>r.cohort==='baseline'&&r.node.verdict==='PASS').length<Math.ceil(baselineSelection.length*0.8))throw Error('Official Node reference unhealthy: fewer than 80% of fixed baseline cases passed; inspect infrastructure');
})().catch(e=>{console.error(e);process.exitCode=1});
