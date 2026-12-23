#!/usr/bin/env python3
"""Exercise packaged Reader OPML through real Rune canvas mouse input.

No injected app actions or synthetic picker gestures. Each run uses a fresh
browser profile; --out must be new so failed evidence is never overwritten.
"""
import argparse,hashlib,json,runpy,tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser();p.add_argument('--site',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--storage',choices=['OPFS','IndexedDB'],default='OPFS');a=p.parse_args()
a.out.mkdir(parents=True,exist_ok=False)
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
report={'scope':'actual packaged formal Web Rune canvas; Reader OPML directory','storage':a.storage,'steps':[],'errors':[],'phase':'startup'}
report['assets']={name:hashlib.sha256((a.site/name).read_bytes()).hexdigest() for name in ['cavetto-foundation.js','apps/feed-reader.js.json','pkg/cavetto_rune_web_host_bg.wasm']}
xml=b'<opml version="2.0"><body><outline text="Reading"><outline text="Example feed" xmlUrl="https://example.com/feed.xml"/></outline></body></opml>'
with sync_playwright() as pw, tempfile.TemporaryDirectory() as profile:
 with product['serve'](a.site,[]) as origin:
  context=pw.chromium.launch_persistent_context(profile,executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1500})
  if a.storage=='IndexedDB':context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined});")
  page=context.new_page();page.on('pageerror',lambda e:report['errors'].append(str(e)))
  for old in context.pages:
   if old!=page:old.close()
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
  def select(key,filename,data,target,text):
   report['phase']=key
   with page.expect_file_chooser() as chooser:
    before,xy=point(key);page.mouse.click(*xy)
   chooser.value.set_files({'name':filename,'mimeType':'application/octet-stream','buffer':data})
   result=node(target,text,before['revision']);report['steps'].append({'action':key,'result':target,'name':result['name']});return result
  def fill(key,value):
   report['phase']=key;_,xy=point(key);page.mouse.click(*xy);page.keyboard.press('Control+A');page.keyboard.insert_text(value)
  try:
   page.goto(origin);snapshot=boot();report['browser']=context.browser.version
   denied=page.evaluate("async()=>{const f=await import('/cavetto-local-file.js');return await f.chooseLocalFile(undefined,['opml']).result}")
   assert denied=={'code':'DENIED'},denied
   report['negativeNoGesture']=denied
   click('nav-reader','article-title');title=node('article-title')['name']
   click('reader-source-menu','reader-open-opml')
   select('reader-open-opml','directory.opml',xml,'reader-opml-preview','1 new')
   click('reader-cancel-opml','reader-opml-status','Import cancelled')
   node('reader-subscription-count','0 subscriptions')
   select('reader-open-opml','directory.opml',xml,'reader-opml-preview','1 new')
   click('reader-confirm-opml','reader-opml-status','Subscriptions saved')
   node('reader-subscription-count','1 subscriptions')
   click('reader-export-opml','reader-opml-status','Exported 1')
   observed=page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const l=await openLibrary();try{return new TextDecoder().decode(await l.readHome('Subscriptions.opml'));}finally{l.close?.();}}""")
   assert 'https://example.com/feed.xml' in observed
   report['opmlBytes']=len(observed.encode());page.screenshot(path=a.out/'opml-export.png')
   click('reader-source-menu','article-title');assert node('article-title')['name']==title
   report['phase']='reload';page.reload();snapshot=boot()
   click('nav-reader','article-title');click('reader-source-menu','reader-subscription-count','1 subscriptions')
   page.screenshot(path=a.out/'reopened.png')
   assert not report['errors'],report['errors'];report['passed']=True
  except Exception:
   page.screenshot(path=a.out/'first-failure.png');report['passed']=False;raise
  finally:
   (a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');context.close()
print('PASS',a.storage,'formal Reader OPML',len(report['steps']),'canvas interactions')
