#!/usr/bin/env python3
"""Check formal Web Home failed-save recovery and retry through the real canvas."""
import argparse,hashlib,json,runpy,tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser();p.add_argument('--site',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--storage',choices=['OPFS','IndexedDB'],default='OPFS');a=p.parse_args()
a.out.mkdir(parents=True,exist_ok=False)
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
report={'scope':'actual packaged formal Web Rune canvas; Home recovery notice, successful reset, one-shot failed add and retry','storage':a.storage,'steps':[],'errors':[],'phase':'startup'}
with sync_playwright() as pw, tempfile.TemporaryDirectory() as profile:
 with product['serve'](a.site,[]) as origin:
  context=pw.chromium.launch_persistent_context(profile,executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1500})
  if a.storage=='IndexedDB':context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined});")
  page=context.new_page();page.on('pageerror',lambda e:report['errors'].append(str(e)))
  for old in context.pages:
   if old!=page:old.close()
  report['assets']={name:hashlib.sha256((a.site/name).read_bytes()).hexdigest() for name in ['cavetto-foundation.js','apps/home.js.json','pkg/cavetto_rune_web_host_bg.wasm']}
  def boot():
   page.wait_for_function("()=>startup.hidden || !retry.hidden",timeout=70000)
   assert page.locator('#startup').is_hidden(),page.locator('#status').inner_text()
   assert len([w for w in page.workers if w.url.endswith('/cavetto-spidermonkey-worker.js')])==8
   return page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
  def node(key,text='',after=0):
   h=page.wait_for_function(product['LOOKUP'],arg=dict(snapshot=snapshot,id=key,text=text,after=after),timeout=20000)
   try:return h.json_value()
   finally:h.dispose()
  def point(key):
   v=node(key);b=v['bounds'];xy=[b['x']+b['width']/2,b['y']+b['height']/2]
   assert 0<=xy[0]<1400 and 0<=xy[1]<1500,(key,xy)
   assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy),(key,xy)
   return v,xy
  def click(key,target,text=''):
   report['phase']=key;before,xy=point(key);page.mouse.click(*xy);after=node(target,text,before['revision'])
   assert after['frame']>=before['frame'];report['steps'].append({'action':key,'result':target,'name':after['name'],'frame':after['frame']});return after
  def absent(key):
   page.wait_for_function("""({snapshot,id})=>{const todo=[JSON.parse(snapshot(true)).gcp?.root];while(todo.length){const n=todo.pop();if(!n)continue;if(n.id===id&&n.bounds?.width>0&&n.bounds.height>0)return false;todo.push(...(n.children||[]));}return true;}""",arg={'snapshot':snapshot,'id':key},timeout=20000)
  def seed():
   page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const l=await openLibrary();try{await l.store('home.previous.json',{version:1,next_id:8,placements:[{id:7,provider:'News',contract:1,size:'Compact',hidden:false}]});await l.store('home.json',{version:999});}finally{l.close?.();}}""")
  try:
   page.goto(origin);snapshot=boot();report['browser']=context.browser.version
   report['phase']='seed-valid-backup-invalid-current';seed();page.reload();snapshot=boot()
   node('home-notice','Showing the previous one')
   if a.storage=='OPFS':
    report['phase']='malformed-current-json-must-use-valid-backup'
    page.evaluate("""async()=>{let d=await navigator.storage.getDirectory();for(const part of ['cavetto-foundation','sandboxes','home','business'])d=await d.getDirectoryHandle(part);const f=await d.getFileHandle('home.json');const w=await f.createWritable();await w.write('{invalid-json');await w.close();}""")
    page.reload();snapshot=boot();node('home-notice','Showing the previous one')
   click('home-edit','home-reset');node('home-placement','1 / 1')
   click('home-reset','home-reset-confirm');click('home-reset-confirm','home-status','Layout reset')
   absent('home-notice');page.screenshot(path=a.out/'successful-reset.png')
   report['phase']='reload-after-success';page.reload();snapshot=boot();absent('home-notice')
   report['phase']='seed-again';seed();page.reload();snapshot=boot();node('home-notice','Showing the previous one')
   click('home-edit','home-add-news')
   page.evaluate("""storage=>{window.__homeFaultHits=0;
    if(storage==='OPFS'){const proto=FileSystemFileHandle.prototype,original=proto.createWritable;proto.createWritable=function(...args){if(this.name==='home.json'&&window.__homeFaultHits===0){window.__homeFaultHits++;return Promise.reject(new DOMException('One-shot storage fault','QuotaExceededError'));}return original.apply(this,args);};}
    else {const proto=IDBObjectStore.prototype,original=proto.put;proto.put=function(value,key){if(this.name==='state'&&key==='sandboxes/home/business/home.json'&&window.__homeFaultHits===0){window.__homeFaultHits++;throw new DOMException('One-shot storage fault','QuotaExceededError');}return original.call(this,value,key);};}
   }""",a.storage)
   report['phase']='failed-add-must-preserve-recovery-and-retry'
   before,xy=point('home-add-news');page.mouse.click(*xy)
   page.wait_for_function('()=>window.__homeFaultHits===1')
   node('home-status','Could not confirm layout save',before['revision'])
   node('home-notice','Showing the previous one')
   report['failedWriteConfirmed']=page.evaluate("async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const l=await openLibrary();try{return {hits:window.__homeFaultHits,current:await l.read('home.json'),previous:await l.read('home.previous.json')};}finally{l.close?.();}}")
   assert report['failedWriteConfirmed']['hits']==1 and report['failedWriteConfirmed']['current']=={'version':999}
   assert len(report['failedWriteConfirmed']['previous']['placements'])==1
   click('home-add-news','home-status','Widget added');absent('home-notice')
   node('home-placement','/ 2')
   report['savedAfterRetry']=page.evaluate("async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const l=await openLibrary();try{return await l.read('home.json');}finally{l.close?.();}}")
   assert [entry['id'] for entry in report['savedAfterRetry']['placements']]==[7,8]
   assert report['savedAfterRetry']['next_id']==9
   page.screenshot(path=a.out/'retried-add.png')
   report['phase']='reload-after-retry';page.reload();snapshot=boot();absent('home-notice')
   click('home-edit','home-placement','/ 2')
   assert not report['errors'],report['errors'];report['passed']=True
  except Exception:
   page.screenshot(path=a.out/'first-failure.png');report['passed']=False;report['uiDiagnostic']=page.evaluate("()=>({status:document.querySelector('#status')?.textContent,retryVisible:!document.querySelector('#retry')?.hidden,faultHits:window.__homeFaultHits})");raise
  finally:
   (a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');context.close()
print('PASS',a.storage,'formal Home recovery',len(report['steps']),'canvas interactions')
