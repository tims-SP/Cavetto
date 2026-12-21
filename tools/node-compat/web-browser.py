import hashlib, http.server, json, os, pathlib, threading
from playwright.sync_api import sync_playwright
root=pathlib.Path(__file__).resolve().parents[2]
source=(root/'tools/node-compat/dist/web.js').read_text()
boot={'source':source,'manifest':json.dumps({'artifact_id':'node-pure-web','node_compat':True,'artifact_digest':hashlib.sha256(source.encode()).hexdigest()})}
handler=lambda *a,**k:http.server.SimpleHTTPRequestHandler(*a,directory=str(root),**k)
server=http.server.ThreadingHTTPServer(('127.0.0.1',0),handler)
threading.Thread(target=server.serve_forever,daemon=True).start()
with sync_playwright() as p:
 browser=p.chromium.launch(headless=True,**({"executable_path":os.environ["CAVETTO_TEST_CHROMIUM"]} if os.environ.get("CAVETTO_TEST_CHROMIUM") else {}))
 page=browser.new_page()
 page.goto(f'http://127.0.0.1:{server.server_port}/')
 result=page.evaluate("""async boot=>{
 const module=await WebAssembly.compileStreaming(fetch('/pkg/cavetto_spidermonkey.wasm'));
 return new Promise((resolve,reject)=>{
 const w=new Worker('/crates/cavetto-spidermonkey/tests/worker.js',{type:'module'});
 const timer=setTimeout(()=>{w.terminate();reject(Error('worker timeout'))},90000);
 w.onmessage=e=>{clearTimeout(timer);w.terminate();resolve(e.data)};
 w.onerror=e=>{clearTimeout(timer);w.terminate();reject(Error(e.message))};w.postMessage({module,input:boot});});
 }""",boot)
 print(json.dumps(result))
 assert 'turns' in result,result
 turn=result['turns'][0];assert '153.9' in turn['engine'],turn
 witness=[]
 for batch in turn['batches']:
  for mutation in batch:
   for part in mutation if isinstance(mutation,list) else []:
    if isinstance(part,str) and part.startswith('{'):
     try: witness.append(json.loads(part))
     except ValueError: pass
 assert any(v.get('status')=='PASS' and v.get('r6_crypto') is True and v.get('r6_contexts')==1000 and v.get('r7_asym',{}).get('concurrent')==1000 and v.get('r81_cipher',{}).get('concurrent')==1000 and v.get('r81_cipher',{}).get('large_payload_bytes')==16384 for v in witness),result
 browser.close()
server.shutdown()
