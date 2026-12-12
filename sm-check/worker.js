import {WASI,File,OpenFile,ConsoleStdout} from './node_modules/@bjorn3/browser_wasi_shim/dist/index.js';
try {
 const logs=[];
 const sink = x => {console.log(x);logs.push(x)};
 const wasi=new WASI(location.search==='?off'?['probe','--pbl-off']:['probe'],[],[new OpenFile(new File([])),ConsoleStdout.lineBuffered(sink),ConsoleStdout.lineBuffered(sink)]);
 const t=performance.now();
 const bytes=await (await fetch('engine.wasm')).arrayBuffer();
 const {module,instance}=await WebAssembly.instantiate(bytes,{wasi_snapshot_preview1:wasi.wasiImport});
 const s=performance.now();
 try{
 const status=wasi.start(instance);
 postMessage({status,logs,load_ms:s-t,exec_ms:performance.now()-s,memory:instance.exports.memory.buffer.byteLength,imports:WebAssembly.Module.imports(module)});
 } catch(e){postMessage({logs,error:String(e),stack:e.stack})}
} catch(e){postMessage({error:String(e),stack:e.stack})}
