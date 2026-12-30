// Spec: docs/specs/node-compat.md
const path=require('node:path'),fs=require('node:fs'),{pathToFileURL}=require('node:url');
const babel=require('@babel/core');
async function loaderBuild(entries,cwd=process.cwd()){
  if(!Array.isArray(entries))throw new TypeError('Expected loader entry list');
  const realCwd=fs.realpathSync(cwd);
  const seen=new Set(),checked=[];
  for(const entry of entries){
    if(typeof entry!=='string')throw new TypeError('Expected loader entry path string');
    const rest=entry.startsWith('./')?entry.slice(2):'';
    if(!rest||rest.includes('\\')||path.posix.isAbsolute(rest)||path.posix.normalize(rest)!==rest||
      rest.split('/').some(part=>!part||part==='.'||part==='..')){
      throw new Error('Expected a normalized ./relative loader entry: '+entry);
    }
    if(seen.has(entry))throw new Error('Duplicate loader entry: '+entry);
    seen.add(entry);
    const ext=path.posix.extname(entry);
    if(ext!=='.cjs'&&ext!=='.mjs')throw new Error('Loader entry must be .cjs or .mjs: '+entry);
    const absolute=path.resolve(cwd,entry);
    let real;
    try{real=fs.realpathSync(absolute);}catch{throw new Error('Loader entry not found: '+entry);}
    if(!real.startsWith(realCwd+path.sep))throw new Error('Loader entry escapes cwd: '+entry);
    if(!fs.statSync(real).isFile())throw new Error('Loader entry must be a file: '+entry);
    checked.push([entry,absolute]);
  }
  const appURL=relative=>pathToFileURL(path.resolve("/app",relative)).href;
  const rows=checked.map(([entry,absolute])=>'['+JSON.stringify(appURL(entry)) + ',()=>require('+JSON.stringify(absolute)+')]');
  const virtual=path.join(__dirname,'cavetto-loader-worker.virtual.cjs');
  const workerEntry=path.join(__dirname,'module-loader-worker.ts');
  const virtualPlugin={name:'cavetto-loader-virtual',setup(build){
    build.onResolve({filter:/cavetto-loader-worker[.]virtual[.]cjs$/},args=>args.path===virtual?{path:virtual}:undefined);
    build.onLoad({filter:/cavetto-loader-worker[.]virtual[.]cjs$/},args=>{
      if(args.path!==virtual)return;
      return {contents:'require("./host-globals.cjs").installEncoding();globalThis.URL=require("whatwg-url").URL;require('+JSON.stringify(workerEntry)+').startLoader(new Map(['+rows.join(',')+']));',
        loader:'js',resolveDir:__dirname};
    });
  }};
  const {workerSource}=require('./build.cjs');
  const source=await workerSource(virtual,{plugins:[virtualPlugin],internalLoader:true});
  const makePlugin=(mainFile='', recordInput)=>({name:'cavetto-dynamic-import',setup(build){
    build.onLoad({filter:/[.][cm]?[jt]s$/, namespace:'file'},args=>{
      const real=fs.realpathSync(args.path);
      if(!real.startsWith(realCwd+path.sep)||real.includes(path.sep+"node_modules"+path.sep))return;
      const ts=real.endsWith("ts");
      const text=fs.readFileSync(real,'utf8');
      if(!text.includes('import'))return;
      const ast=babel.parseSync(text,{filename:real,babelrc:false,configFile:false,
        parserOpts:{createImportExpressions:true,plugins:ts?["typescript"]:[]},sourceType:"unambiguous"});
      const positions=[];
      babel.traverse(ast,{ImportExpression({node}){positions.push(node.start);}});
      if(!positions.length)return;
      // Registered factories run relative to the guest cwd. Their lexical
      // __filename is authoritative even when cwd is not /app.
      const parent=args.path===mainFile
        ? 'globalThis.__cavettoNodeModules.url.pathToFileURL(__filename).href'
        : JSON.stringify(appURL(path.relative(realCwd,real)));
      recordInput?.(args.path, text);
      let out=text;
      for(const offset of positions.sort((a,b)=>b-a)){
        out=out.slice(0,offset)+'globalThis.__cavettoImport.bind(null,'+parent+')'+out.slice(offset+6);
      }
      return {contents:out,loader:ts?"ts":"js"};
    });
  }});
  return {workers:{'cavetto:module-hooks':source},plugin:makePlugin(),factoryPlugin:makePlugin};
}
module.exports={loaderBuild};
