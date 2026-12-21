// Node source files are bundled unchanged. The deterministic sample is
// stratified by module, with additional explicitly named API-focused cases.
// Node executes the original file and original common harness separately.
// Cohort membership and denominators come from official-cohorts.json; a cohort
// is frozen once added and new scope is only appended under a new cohort key.
const fs=require('node:fs'),path=require('node:path'),os=require('node:os'),cp=require('node:child_process'),esbuild=require('esbuild');
const {base,app,workerSource}=require('./build.cjs');
const [checkout,exe,out]=process.argv.slice(2).map(x=>path.resolve(x));
const here=__dirname,root=path.join(checkout,'test','parallel');
const manifest=JSON.parse(fs.readFileSync(path.join(here,'official-cohorts.json'),'utf8'));
const groups=['http','https','fs','dns','zlib'];
const inventory={},cjsInventory={};
for(const group of groups){
 const all=fs.readdirSync(root).filter(n=>n.startsWith('test-'+group+'-')).sort();
 inventory[group]=all;cjsInventory[group]=all.filter(n=>n.endsWith('.js'));
}
const { createHash } = require("node:crypto");
const bootstrap = path.join(here, "dist/bootstrap.js");
const destination = path.join(out, "report.json");

function checkSource() {
  const git = (...args) => cp.execFileSync("git", ["-C", checkout, ...args], { encoding: "utf8" }).trim();
  if (process.version !== "v" + manifest.reference_node_version) {
    throw Error("official comparison requires Node " + manifest.reference_node_version);
  }
  const commit = git("rev-parse", "HEAD");
  if (commit !== manifest.node_source_commit) throw Error("unexpected Node source revision: " + commit);
  // HEAD alone would allow local changes in official test bodies, common or fixtures.
  if (git("status", "--porcelain", "--untracked-files=all", "--ignored=matching", "--", "test")) {
    throw Error("official Node test checkout has local changes");
  }
  return commit;
}

function sha256(file) {
  const fd = fs.openSync(file, "r");
  try {
    const digest = createHash("sha256");
    const buffer = Buffer.allocUnsafe(65536);
    for (;;) {
      const used = fs.readSync(fd, buffer, 0, buffer.length);
      if (!used) return digest.digest("hex");
      digest.update(buffer.subarray(0, used));
    }
  } finally {
    fs.closeSync(fd);
  }
}

function inputs() {
  return {
    node_async: sha256(exe),
    "bootstrap.js": sha256(bootstrap),
    "official-cohorts.json": sha256(path.join(here, "official-cohorts.json")),
    "official-common.cjs": sha256(path.join(here, "official-common.cjs")),
    "official-baseline.cjs": sha256(__filename),
  };
}

const actualNode = checkSource();
if (fs.existsSync(destination)) throw Error("official report exists, select another output directory");
const inputHashes = inputs();
const cohortOrder=Object.keys(manifest.cohorts);
const seen=new Set(),selected=new Set(),cohortOf={};
const selections={};
for(const key of cohortOrder){
 const spec=manifest.cohorts[key];
 if(!Array.isArray(spec.selection)||spec.selection.length!==spec.denominator)throw Error('cohort denominator mismatch '+key);
 if(new Set(spec.selection).size!==spec.selection.length)throw Error('duplicate within cohort '+key);
 for(const name of spec.selection){
  if(!fs.existsSync(path.join(root,name)))throw Error('missing official source '+key+' '+name);
  if(seen.has(name))throw Error('official sample reused across cohorts: '+name);
  seen.add(name);selected.add(name);cohortOf[name]=key;
 }
 selections[key]=[...spec.selection];
}
const totalDeclared=cohortOrder.reduce((n,k)=>n+manifest.cohorts[k].denominator,0);
if(totalDeclared!==manifest.total_denominator)throw Error('manifest total_denominator mismatch');
const baselineSelection=selections.baseline,extendedSelection=selections.extended;
const r5Selection=selections.r5,r6Selection=selections.r6,r7Selection=selections.r7,r81Selection=selections.r81,r82Selection=selections.r82||[];
for(const group of ['crypto','webcrypto','async-local-storage','async-hooks']){inventory[group]=fs.readdirSync(root).filter(n=>n.startsWith('test-'+group+'-')).sort();cjsInventory[group]=inventory[group].filter(n=>n.endsWith('.js'))}
fs.mkdirSync(out, { recursive: true });
const pending = fs.mkdtempSync(path.join(out, "run-"));
const checkpoint = path.join(pending, "report.partial.json");
const dataRoot = fs.mkdtempSync(path.join(os.tmpdir(), "official-core-"));
const loopback=process.platform==='win32'?/Loopback Pseudo-Interface/:/lo/;
const hasIPv6=Object.entries(os.networkInterfaces()).some(([name,entries])=>
 loopback.test(name)&&entries?.some(entry=>entry.family==='IPv6'));
const shimPath=path.join(here,'official-common.cjs');
const fixtureDir=path.join(checkout,'test','fixtures');
// Isolate the original test tree from Cavetto's parent package.json type=module.
// Do not rewrite the official test files or modify their assertions.
const referenceRoot=fs.mkdtempSync(path.join(os.tmpdir(),'official-node-reference-'));

const referenceParallel=path.join(referenceRoot,'test','parallel');

const report={input_sha256:inputHashes,node_source:actualNode,node_version:process.version,inventory,cjsInventory,baseline_selected:baselineSelection,extended_selected:extendedSelection,r5_selected:r5Selection,r6_selected:r6Selection,r7_selected:r7Selection,r81_selected:r81Selection,r82_selected:r82Selection,cohorts_manifest:{file:'official-cohorts.json',total_denominator:manifest.total_denominator,denominators:Object.fromEntries(cohortOrder.map(k=>[k,manifest.cohorts[k].denominator]))},selected:[...selected].sort(),sampling:'8 evenly spaced filenames per module excluding resource-intensive patterns, plus predeclared API-focused tests. Only CommonJS .js source files sampled; ESM and other files remain unverified.',results:[]};
function run(command,args,env,timeout){const r=cp.spawnSync(command,args,{encoding:'utf8',timeout,env:{...process.env,...env},maxBuffer:8*1024*1024});return {status:r.status,signal:r.signal,error:r.error?.code,output:(r.stdout||'')+'\n'+(r.stderr||'')};}
(async()=>{
 fs.cpSync(path.join(checkout, "test"), path.join(referenceRoot, "test"),
           { recursive: true, verbatimSymlinks: true });
 for(const name of report.selected){
  const source=path.join(root,name);const target=path.join(pending,name+'.bundle.js');
  const fixtures={};
  const sourceText=fs.readFileSync(source,'utf8');
  const tlsEnv={};
  if(name.startsWith('test-https-')){
   const read=leaf=>fs.readFileSync(path.join(fixtureDir,'keys',leaf),'utf8');
   // Use only the pinned upstream test identities. the TLS provider still verifies peers.
   if(sourceText.includes('agent1-key.pem')){
    tlsEnv.BENCH_SERVER_CERT=read('agent1-cert.pem');
    tlsEnv.BENCH_SERVER_KEY=read('agent1-key.pem');
    tlsEnv.BENCH_HOST_CA=read('ca1-cert.pem');
    // Host-owned DNS aliases for this loopback service. SNI stays unchanged.
    tlsEnv.BENCH_TLS_ALIASES=JSON.stringify({localhost:'agent1','example.org':'agent1'});
   }else if(sourceText.includes('rsa_private.pem')&&sourceText.includes('rsa_cert.crt')){
    tlsEnv.BENCH_SERVER_CERT=read('rsa_cert.crt');
    tlsEnv.BENCH_SERVER_KEY=read('rsa_private.pem');
    // The localhost fixture is its own issuer. Trust only the pinned test
    // identity, across the entire fixture group, with hostname checks on.
    tlsEnv.BENCH_HOST_CA=read('rsa_cert.crt');
   }
  }
  for(const match of sourceText.matchAll(/fixtures\.(?:path|readSync)\(['"]\/?([^'"]+)['"]\)/g)){
   const f=path.resolve(fixtureDir,match[1]);
   if(!f.startsWith(fixtureDir+path.sep)||!fs.existsSync(f)||!fs.statSync(f).isFile()||fs.statSync(f).size>1024*1024)continue;
   fixtures[match[1]]=fs.readFileSync(f).toString('base64');
  }
  // Some crypto tests load dynamically named key fixtures. Stage the
  // original, bounded key fixture directory for the new cohort.
  if(r7Selection.includes(name)||/fixtures\.(?:readKeys?|readSync|path)\(\s*(?:\[\s*)?['"](?:keys\b|[^'"]+\.(?:pem|crt|der))/.test(sourceText)){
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
  const dnsOrder=flags.find(f=>f.startsWith("--dns-result-order="))?.split("=")[1];
  const badFlag=flags.find(f=>!allowedFlags.has(f));
  const node=badFlag?{status:null,error:'REFERENCE_FLAG_UNSUPPORTED',output:'unsupported Node test flag '+badFlag}:run(process.execPath,[...flags,reference],{NODE_TEST_DIR:dataRoot},4000);
  const exposeGc=flags.includes('--expose-gc');
  const gcBootstrap=exposeGc?`
   (()=>{
    let gcSequence=0;
    // The native test driver collects between turns. No GC control is
    // published in ordinary applications or in tests without --expose-gc.
    Object.defineProperty(globalThis,'gc',{configurable:true,writable:true,value(){
      const request={status:'OFFICIAL_BODY_DONE',gcSequence:++gcSequence};
      cavettoEmit(JSON.stringify([['text',2,JSON.stringify(request)]]));
    }});
   })();`:'';
  let core;
  const harness={name:'official-common-adapter',setup(b){
    if(flags.includes('--expose-internals')){
     b.onResolve({filter:/^internal\/test\/binding$/},()=>({path:'test-binding',namespace:'common'}));
     b.onResolve({filter:/^internal\/fs\/utils$/},()=>({path:path.join(here,'fs-flags.ts')}));
     b.onResolve({filter:/^internal\/crypto\/util$/},()=>({path:'hash-handle',namespace:'common'}));
    }
    // Nested crypto fixtures resolve the same upstream test/common helpers.
    b.onResolve({filter:/^\.\.\/\.\.\/common(\/.*)?$/},args=>{
     if(args.importer.startsWith(fixtureDir+path.sep))return {path:args.path.slice(3),namespace:'common'};
    });
    b.onResolve({filter:/^_http_server$/},()=>({path:'http-server-symbols',namespace:'common'}));
    b.onResolve({filter:/^\.\.\/common\/(dns|internet)$/},args=>({path:path.join(checkout,'test/common',path.basename(args.path)+'.js')}));
    b.onResolve({filter:/^\.\.\/common\/countdown$/},()=>({path:path.join(checkout,'test/common/countdown.js')}));
    b.onResolve({filter:/^\.\/$/},args=>args.importer===path.join(checkout,'test/common/countdown.js')?{path:'../common',namespace:'common'}:undefined);
    b.onResolve({filter:/^(\.\.\/common)(\/.*)?$/},args=>({path:args.path,namespace:'common'}));
    b.onLoad({filter:/.*/,namespace:'common'},args=>{
     if(args.path==='test-binding')return {contents:`
       const bindings=require('dns')[Symbol.for('cavetto.dns.bindings')];
       process.emitWarning('These APIs are for internal testing only. Do not use them.','internal/test/binding');
       exports.internalBinding=name=>{
        if(Object.hasOwn(bindings,name))return bindings[name];
        throw Object.assign(Error('unsupported internal binding '+name),{code:'HARNESS_UNSUPPORTED'});
       };`,resolveDir:here};
     if(args.path==='hash-handle')return {contents:"exports.kHandle=Symbol.for('cavetto.crypto.hashHandle')"};
     if(args.path==='http-server-symbols')return {contents:"exports.kConnectionsCheckingInterval=Symbol.for('cavetto.http.connectionsCheckingInterval')"};
     if(args.path==='../common')return {contents:'module.exports=require('+JSON.stringify(shimPath)+').common',resolveDir:here};
     if(args.path==='../common/net')return {contents:`const net=require('net');
       exports.hasMultiLocalhost=()=>net[Symbol.for('cavetto.net.canBindLoopback')]('127.0.0.2');`,resolveDir:here};
     if(args.path==='../common/tmpdir')return {contents:`const fs=require('fs'),path=require('path');let refreshed=false;const root='/official-tmp';module.exports={path:root,resolve:(...parts)=>path.resolve(root,...parts),refresh(){if(refreshed)throw Object.assign(Error('repeat tmpdir refresh unsupported'),{code:'HARNESS_UNSUPPORTED'});refreshed=true;fs.mkdirSync(root,{recursive:true})}}`,resolveDir:here};
     if(args.path==='../common/crypto')return {contents:`
       const version=process.versions.openssl?.split('.').map(v=>parseInt(v,10));
       function hasOpenSSL(major=0,minor=0,patch=0){
        if(!version)return false;
        const target=[major,minor,patch];
        for(let i=0;i<3;i++)if(version[i]!==target[i])return version[i]>target[i];
        return true;
       }
       module.exports={hasOpenSSL,hasOpenSSL3:hasOpenSSL(3),isBoringSSL:false,hasFIPS:()=>false};`,resolveDir:here};
     if(args.path==='../common/fixtures')return {contents:`const path=require('path');const fs=require('fs'),root='/official-fixtures';const p=(...s)=>path.join(root,...s);module.exports={path:p,fixturesDir:root,readKey:(n,e)=>fs.readFileSync(p('keys',n),e),readKeys:(e,...n)=>n.map(v=>fs.readFileSync(p('keys',v),e)),readSync:(n,e)=>fs.readFileSync(p(...(Array.isArray(n)?n:[n])),e)}`,resolveDir:here};
     return {contents:'throw Object.assign(Error('+JSON.stringify('unsupported '+args.path)+'),{code:"HARNESS_UNSUPPORTED"})',resolveDir:here};
    });
  }};
  try{
   let banner;
   // Predeclare same-file workers at bundle time. Run the original entry
   // again in its own realm, with independent mustCall/exit assertions.
   if(/\bnew\s+Worker\(\s*__filename\b/.test(sourceText)){
    const filename='/official-source/'+name;
    const fixtureFs={name:'worker-fixture-view',setup(b){
     b.onResolve({filter:/^(node:)?fs$/},()=>({path:'fixtures',namespace:'worker-fixtures'}));
     b.onLoad({filter:/.*/,namespace:'worker-fixtures'},()=>({contents:`
      const files=${JSON.stringify(fixtures)};
      exports.readFileSync=(file,enc)=>{
       const prefix='/official-fixtures/';
       const key=file.slice(prefix.length);
       if(!file.startsWith(prefix)||!Object.hasOwn(files,key))throw Error('Unavailable worker fixture');
       const data=Buffer.from(files[key],'base64');
       return enc?data.toString(enc):data;
      };`}));
    }};
    const child=await workerSource(source,{plugins:[harness,fixtureFs],
     define:{__filename:JSON.stringify(filename),__dirname:JSON.stringify('/official-source')},
     after:`const h=require(${JSON.stringify(shimPath)});
      const take=globalThis.__cavettoThreadTake;
      globalThis.__cavettoThreadTake=()=>{const result=take();if(JSON.parse(result).done)h.finish(0,true);return result};`});
    banner={js:'// cavetto-workers '+JSON.stringify({[filename]:child}).replaceAll('\u2028','\\u2028').replaceAll('\u2029','\\u2029')};
   }
   await esbuild.build({...base,banner,stdin:{contents:`const h=require(${JSON.stringify(shimPath)});try{${gcBootstrap}process.execArgv=${JSON.stringify(flags)};h.init(${JSON.stringify(fixtures)},${JSON.stringify(name)},${JSON.stringify(fs.readFileSync(source).toString('base64'))});${dnsOrder?'require("dns").setDefaultResultOrder('+JSON.stringify(dnsOrder)+');':''}require(${JSON.stringify(source)});h.bodyDone()}catch(e){h.fail(e)}`,resolveDir:here},outfile:target,define:{__filename:JSON.stringify('/official-source/'+name),__dirname:JSON.stringify('/official-source')},plugins:[harness,app],logLevel:'silent'});
   const r=run(exe,[bootstrap,target,path.join(dataRoot,name)],{...tlsEnv,BENCH_EXPOSE_GC:exposeGc?'1':'0',...(process.platform==='linux'&&/\bPIPE\b/.test(sourceText)?{BENCH_UNIX_LISTEN:'/official-tmp/node.sock'}:{}),BENCH_DENY:'1',BENCH_UDP_LOCAL:/^test-(dns-|https-autoselectfamily)/.test(name)?'1':'0',BENCH_OFFICIAL_LISTEN:(r5Selection.includes(name)||/^test-(?:https?\-|async-local-storage-http)/.test(name))?'1':'0',BENCH_APP_FILES:'1',BENCH_DNS_HOSTS:'localhost',BENCH_TEST_IPV6:hasIPv6?'1':'0',BENCH_TEST_PLATFORM:process.platform},4000);
   const item=r.output.match(/^result=(\{.*\})$/m);
   let result;try{result=item?JSON.parse(item[1]):null}catch{}
   core={status:r.status,verdict:result?.verdict==='PASS'&&r.status!==0?'FAIL_RESOURCE':result?.verdict||(r.error==='ETIMEDOUT'?'TIMEOUT':'FAIL'),result,output:r.output.slice(-2000)};
  }catch(e){core={verdict:'BUNDLE_UNSUPPORTED',output:String(e).slice(0,2000)}}
  const nodeVerdict=node.error==='REFERENCE_FLAG_UNSUPPORTED'?'REFERENCE_FLAG_UNSUPPORTED':node.error==='ETIMEDOUT'?'TIMEOUT':node.status===0?(/\bSKIP\b/i.test(node.output)?'SKIP':'PASS'):'FAIL';
  report.results.push({name,cohort:cohortOf[name],node_flags:flags,node:{verdict:nodeVerdict,output:node.output.slice(-600)},core});
  fs.writeFileSync(checkpoint,JSON.stringify(report,null,2)+'\n');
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
 if(r82Selection.length)report.r82_summary=summarize(report.results.filter(r=>r.cohort==='r82'));
 console.log('SUMMARY',JSON.stringify(report.summary));console.log('EXTENDED_SUMMARY',JSON.stringify(report.extended_summary));console.log('R5_SUMMARY',JSON.stringify(report.r5_summary));console.log('R6_SUMMARY',JSON.stringify(report.r6_summary));console.log('R7_SUMMARY',JSON.stringify(report.r7_summary));console.log('R81_SUMMARY',JSON.stringify(report.r81_summary));
 console.log('R82_SUMMARY',JSON.stringify(report.r82_summary));
 fs.writeFileSync(checkpoint,JSON.stringify(report,null,2)+'\n');
 checkSource();
 if (JSON.stringify(inputs()) !== JSON.stringify(inputHashes)) {
   throw Error("official inputs changed while the comparison was running");
 }
 // Publish the complete file exclusively. A simultaneous run may only keep
 // its own partial report. Never overwrite another run or expose a short JSON.
 fs.linkSync(checkpoint, destination);
 fs.rmSync(pending, { recursive: true, force: true });
 if(report.results.filter(r=>r.cohort==='baseline'&&r.node.verdict==='PASS').length<Math.ceil(baselineSelection.length*0.8))throw Error('Official Node reference unhealthy: fewer than 80% of fixed baseline cases passed; inspect infrastructure');
})().catch(error => {
  console.error(error);
  process.exitCode = 1;
}).finally(() => {
  fs.rmSync(dataRoot, { recursive: true, force: true });
  fs.rmSync(referenceRoot, { recursive: true, force: true });
});
