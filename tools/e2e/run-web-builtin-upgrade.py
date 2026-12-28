#!/usr/bin/env python3
"""Compatibility fixture with genuine old artifacts: normal review, deployment update, fail-closed re-review.
Spec: docs/product/features/FTR-ECO-003-article-save.md. Never edits persistent grants directly.
"""
import argparse,hashlib,json,os,runpy,tempfile,threading
from contextlib import contextmanager
from http.server import SimpleHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser();p.add_argument('--old-fixture',type=Path,required=True);p.add_argument('--new-site',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--storage',choices=['OPFS','IndexedDB'],default='OPFS');a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
@contextmanager
def deployment_server(site,requests):
 headers=(site/'_headers').read_text().strip().splitlines()[1:]
 class Static(SimpleHTTPRequestHandler):
  def __init__(self,*args,**kwargs):super().__init__(*args,directory=site,**kwargs)
  def log_message(self,*args):pass
  def send_head(self):
   # Immutable release directories can have decreasing mtimes when the live
   # deployment pointer changes. Always serve current bytes; mtime-only 304
   # responses would simulate the wrong deployed generation.
   conditional='If-Modified-Since' in self.headers
   if conditional:del self.headers['If-Modified-Since']
   if self.path=='/offline.js':requests.append({'path':self.path,'conditionalRemoved':conditional,'sha256':hashlib.sha256((site/'offline.js').read_bytes()).hexdigest()})
   return super().send_head()
  def end_headers(self):
   for line in headers:
    key,value=line.strip().split(': ',1);self.send_header(key,value)
   super().end_headers()
 with ThreadingHTTPServer(('127.0.0.1',0),Static) as server:
  thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
  try:yield f'http://127.0.0.1:{server.server_port}/'
  finally:server.shutdown();thread.join()

report={'scope':'compatibility fixture using genuine historical application artifacts under current generic coordinator; not historical release acceptance','storage':a.storage,'steps':[],'errors':[],'phase':'startup'}
with tempfile.TemporaryDirectory(prefix='builtin-deployment-') as deployment,tempfile.TemporaryDirectory(prefix='cavetto-profile-') as profile,sync_playwright() as pw:
 live=Path(deployment)/'site';live.symlink_to(a.old_fixture.resolve(),target_is_directory=True)
 with deployment_server(live,report.setdefault('workerRequests',[])) as origin:
  c=pw.chromium.launch_persistent_context(profile,executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1500})
  if a.storage=='IndexedDB':c.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined});")
  page=c.new_page();page.on('pageerror',lambda e:report['errors'].append(str(e)))
  for other in c.pages:
   if other!=page:other.close()
  def boot():
   page.wait_for_function('()=>startup.hidden || !retry.hidden',timeout=70000);assert page.locator('#startup').is_hidden(),page.locator('#status').inner_text()
   return page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
  def node(key,text='',after=0):
   handle=page.wait_for_function(product['LOOKUP'],arg={'snapshot':snapshot,'id':key,'text':text,'after':after},timeout=20000)
   try:return handle.json_value()
   finally:handle.dispose()
  def point(key):
   item=node(key);b=item['bounds'];xy=[b['x']+b['width']/2,b['y']+b['height']/2];assert 0<=xy[0]<1400 and 0<=xy[1]<1500,(key,xy)
   assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy);return item,xy
  def click(key,target,text=''):
   report['phase']=key;before,xy=point(key);page.mouse.click(*xy);after=node(target,text,before['revision']);report['steps'].append({'action':key,'result':target,'frame':after['frame']});return after
  def audit():
   return page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const l=await openLibrary();try{
    const roles=['staging-board','file-manager'];const active={};for(const role of roles){const b=await(await fetch('/apps/'+role+'.js.json')).json();active[role]=JSON.parse(b.manifest).artifact_digest;}
    const intent=await l.read('last-save.json');return {backend:l.backend,active,policy:await l.read('builtin-access.json'),intent,
      text:intent?.result?.status==='saved'?new TextDecoder().decode(await l.contents(intent.result.file,intent.bytes)):null};
   }finally{l.close?.();}}""")
  try:
   page.goto(origin);snapshot=boot();report['browser']=c.browser.version
   click('nav-apps','provider-save-status','Allowed');click('provider-save-revoke','provider-save-status','Not allowed')
   click('provider-save-allow','provider-save-confirm');click('provider-save-confirm','provider-save-status','Allowed')
   approved=audit();assert approved['backend']==a.storage
   assert approved['policy']['rules']['save']['grant']['caller']['digest']==approved['active']['staging-board']
   assert approved['policy']['rules']['save']['grant']['provider']['digest']==approved['active']['file-manager']
   click('nav-reader','article-title','Save a story');click('collect','board-title','Save a story');click('save-as','picker-title','Save a story');click('save-documents','file-receipt-toggle')
   old=audit();assert old['intent']['result']['status']=='saved';report['old']=old
   page.wait_for_function('()=>Boolean(navigator.serviceWorker.controller)',timeout=45000)
   next_link=Path(deployment)/'next';next_link.symlink_to(a.new_site.resolve(),target_is_directory=True);os.replace(next_link,live)
   report['phase']='normal-service-worker-update'
   update=page.evaluate("""async()=>{const r=await navigator.serviceWorker.ready;await r.update();const w=r.installing || r.waiting;if(w&&!['installed','activated'].includes(w.state))await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error('update timeout')),45000);w.addEventListener('statechange',()=>{if(['installed','activated'].includes(w.state)){clearTimeout(timer);resolve();}else if(w.state==='redundant'){clearTimeout(timer);reject(Error('update rejected'));}});});return {waiting:r.waiting?.state || null};}""")
   report['update']=update;page.close()
   # Closing the only controlled page allows the ordinary waiting worker to activate.
   for worker in c.service_workers:
    try:worker.evaluate("""async()=>{const deadline=Date.now()+10000;while(self.registration.waiting || self.registration.active?.state!=='activated'){if(Date.now()>deadline)throw Error('activation timeout');await new Promise(resolve=>setTimeout(resolve,20));}}""")
    except Exception as e:report.setdefault('retiredWorkerObservations',[]).append(type(e).__name__)
   page=c.new_page();page.on('pageerror',lambda e:report['errors'].append(str(e)));page.goto(origin);snapshot=boot()
   click('nav-apps','provider-save-status','Not allowed');changed=audit()
   assert changed['active']!=old['active'];assert changed['policy']==old['policy'],'release update rewrote authority without review'
   assert changed['text']==old['text'] and changed['intent']==old['intent'];report['afterUpdateBeforeReview']=changed
   click('nav-board','board-title','Save a story');before,xy=point('save-as');page.mouse.click(*xy)
   page.evaluate('()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))')
   # A disabled control need not commit a new frame. Require a painted denial
   # on the same Board, not just the absence of a picker on an empty page.
   blocked=page.evaluate("""snapshot => {
     const {sceneRevision:revision, frameSeq:frame, gcp} = JSON.parse(snapshot(true));
     const pending = [gcp?.root], nodes = [];
     while (pending.length) {
       const node = pending.pop();
       if (!node) return null;
       nodes.push(node);
       pending.push(...(node.children || []));
     }
     const visible = id => {
       const hits = nodes.filter(node => node.id === id);
       const bounds = hits[0]?.bounds;
       return hits.length === 1 && bounds?.width > 0 && bounds.height > 0 ? hits[0] : null;
     };
     const picker = ["picker-title", "save-documents", "save-archive", "save-cancel"];
     return {revision, frame, title:visible("board-title")?.name === "Save a story for later",
       disabled:visible("save-as")?.states?.enabled === false,
       explained:visible("save-blocked")?.name?.includes("Reader to Board and Board to Files"),
       absent:!nodes.some(node => picker.includes(node.id))};
   }""",snapshot)
   assert blocked and blocked['revision']>=before['revision'] and blocked['frame']>=before['frame']
   assert all(blocked.get(k) is True for k in ('title','disabled','explained','absent'))
   report['blockedSave']=blocked
   assert audit()['intent']==old['intent'];page.screenshot(path=a.out/'changed-pair-unavailable.png')
   click('nav-apps','provider-save-status','Not allowed');click('provider-save-allow','provider-save-confirm');click('provider-save-confirm','provider-save-status','Allowed')
   rebound=audit();assert rebound['policy']['rules']['save']['grant']['caller']['digest']==rebound['active']['staging-board'];assert rebound['policy']['rules']['save']['grant']['provider']['digest']==rebound['active']['file-manager']
   assert rebound['policy']['rules']['save']['generation']>old['policy']['rules']['save']['generation']
   click('nav-board','board-title','Save a story');click('save-as','picker-title','Save a story');click('save-archive','file-receipt-toggle')
   final=audit();assert final['intent']['result']['status']=='saved' and final['intent']['result']['file'].startswith('Archive/')
   assert final['text']==old['text'] and final['intent']['result']['sha256']==old['intent']['result']['sha256'];report['final']=final
   assert not report['errors'],report['errors'];report['passed']=True;page.screenshot(path=a.out/'new-pair-reviewed.png')
  except Exception:
   try:report['observedFailureState']=audit()
   except Exception as error:report['observedFailureAuditError']=type(error).__name__
   report['passed']=False;page.screenshot(path=a.out/'first-failure.png');raise
  finally:
   (a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');c.close()
print('PASS',a.storage,'genuine old pair requires explicit new review',len(report['steps']),'Canvas actions')
