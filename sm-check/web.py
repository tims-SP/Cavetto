import threading,http.server,json,sys
from playwright.sync_api import sync_playwright
server=http.server.ThreadingHTTPServer(('127.0.0.1',0),http.server.SimpleHTTPRequestHandler)
threading.Thread(target=server.serve_forever,daemon=True).start()
with sync_playwright() as p:
 for name in sys.argv[1:] or ['chromium','firefox','webkit']:
  opts={}
  b=getattr(p,name).launch(**opts)
  page=b.new_page()
  page.goto(f'http://127.0.0.1:{server.server_port}/worker.js')
  results=[]
  for mode in ['on','off','off','on','on','off']:
   r=page.evaluate("""mode=>new Promise(resolve=>{
    let w=new Worker('/worker.js?'+mode,{type:'module'});
    function finish(value){clearTimeout(timer);w.terminate();resolve(value)}
    const timer=setTimeout(()=>finish({error:'timeout'}),60000);
    w.onmessage=e=>finish(e.data);w.onerror=e=>finish({error:e.message});
   })""",mode)
   r.update(browser=b.version,mode=mode)
   results.append(r)
   json.dump(results,open(name+'-runs.json','w'),indent=2)
   print(name,mode,r.get('status'),r.get('exec_ms'),r.get('error'),flush=True)
   assert r.get('status')==0 and r['logs'][-1]=='engine dropped'
   assert 'debugger=7->42' in r['logs'] and r['logs'].count('promise=42')==2
   assert sum('sum=50184833 ' in x for x in r['logs'])==11
   assert 'JSJITCOMPILER_PORTABLE_BASELINE_ENABLE='+str(int(mode=='on')) in r['logs']
  b.close()
