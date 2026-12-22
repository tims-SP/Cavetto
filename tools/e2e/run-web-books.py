#!/usr/bin/env python3
"""Actual packaged Web Books canvas flow. Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md."""
import argparse,hashlib,json,runpy,tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser();p.add_argument('--site',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--sharing',action='store_true');p.add_argument('--faults',action='store_true');p.add_argument('--rapid',action='store_true');p.add_argument('--review-save',action='store_true');p.add_argument('--trace-input',action='store_true');p.add_argument('--storage',choices=['OPFS','IndexedDB'],default='OPFS');a=p.parse_args()
a.out.mkdir(parents=True,exist_ok=False)
ROOT=Path(__file__).resolve().parents[2]
product=runpy.run_path(str(ROOT/'tools/e2e/run-web-product.py'))
report={'scope':'actual packaged formal Web Rune canvas; plain TXT Books search, annotations and source excerpt persistence','storage':a.storage,'steps':[],'errors':[],'phase':'startup'}
report['assets']={name:hashlib.sha256((a.site/name).read_bytes()).hexdigest() for name in ['cavetto-foundation.js','apps/books.js.json','pkg/cavetto_rune_web_host_bg.wasm']}
book=('Plain acceptance\n\n'+'\n\n'.join('Passage '+str(i) for i in range(24))+'\n\nneedle final target\n').encode()
with sync_playwright() as pw, tempfile.TemporaryDirectory(dir='/workspace/scratch/browser-tmp') as profile:
 with product['serve'](a.site,[]) as origin:
  context=pw.chromium.launch_persistent_context(profile,executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1500})
  if a.storage=='IndexedDB':context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined});")
  if a.trace_input:
   context.add_init_script("""(()=>{if(!['http:','https:'].includes(location.protocol))return;window.__inputTrace=[];import('/cavetto-spidermonkey.js').then(({SpiderMonkeyWorker})=>{const original=SpiderMonkeyWorker.prototype.postMessage;SpiderMonkeyWorker.prototype.postMessage=function(command){if(!this.__traceAttached){this.__traceAttached=true;const callback=this.onmessage;this.onmessage=event=>{if(event.data?.type==='cmd_result')window.__inputTrace.push({type:'result',id:event.data.id,ok:event.data.ok,error:event.data.error});return callback?.(event);};}if(command.resolveInput){const resolve=command.resolveInput;command.resolveInput=()=>{const events=resolve();window.__inputTrace.push({type:'input',id:command.id,events:events.map(({public_id,event_type,scene_revision})=>({public_id,event_type,scene_revision}))});return events;};}return original.call(this,command);};});})();""")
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
   report['phase']=key;before,xy=point(key);page.mouse.click(*xy);page.keyboard.press('Control+A');page.keyboard.insert_text(value)
   if not a.rapid:page.wait_for_function("""({snapshot,key,value,after})=>{const snap=JSON.parse(snapshot(true));if(snap.sceneRevision<=after)return false;const stack=[snap.gcp?.root];while(stack.length){const node=stack.pop();if(!node)continue;if(node.id===key && node.value===value)return true;stack.push(...(node.children||[]));}return false;}""",arg={'snapshot':snapshot,'key':key,'value':value,'after':before['revision']},timeout=20000)
  def fault(kind):
   page.evaluate("""kind=>{
    const key='builtin-access.json';window.__builtinFaultHits=0;
    if(navigator.storage?.getDirectory && navigator.locks){
      const proto=FileSystemFileHandle.prototype,method=kind==='read'?'getFile':'createWritable',original=proto[method];
      proto[method]=function(...args){if(this.name===key && window.__builtinFaultHits===0){window.__builtinFaultHits++;throw new DOMException('One-shot connection storage fault',kind==='read'?'NotReadableError':'QuotaExceededError');}return original.apply(this,args);};
      window.__restoreBuiltinFault=()=>{proto[method]=original;};
    }else{
      const proto=IDBObjectStore.prototype,method=kind==='read'?'get':'put',original=proto[method];
      proto[method]=function(...args){const path=kind==='read'?args[0]:args[1];if(this.name==='state'&&path==='system/presentation/'+key&&window.__builtinFaultHits===0){window.__builtinFaultHits++;throw new DOMException('One-shot connection storage fault','QuotaExceededError');}return original.apply(this,args);};
      window.__restoreBuiltinFault=()=>{proto[method]=original;};
    }
   }""",kind)
  def restore_fault(kind):
   hits=page.evaluate("()=>{window.__restoreBuiltinFault();return window.__builtinFaultHits;}")
   assert hits==1,(kind,hits);report.setdefault('faults',[]).append({'kind':kind,'actualIOHits':hits})
  def audit_access():
   return page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const library=await openLibrary();try{const intent=await library.read('last-save.json');return {policy:await library.read('builtin-access.json'),board:await library.read('board.json'),exported:intent?.result?.status==='saved' ? new TextDecoder().decode(await library.contents(intent.result.file,intent.bytes)) : null};}finally{library.close?.();}}""")
  try:
   page.goto(origin);snapshot=boot();report['browser']=context.browser.version
   click('nav-files','files-import')
   select('files-import','acceptance-book.txt',book,'files-import-status','Imported')
   click('nav-books','book-import');click('book-import','book-passage')
   fill('book-text-search','needle final target')
   click('book-find-text','book-text-matches','Matching passages · 1')
   click('book-match-next','book-passage','needle final target')
   click('book-highlight','book-highlight','Clear highlight')
   click('book-edit-note','book-note-draft');fill('book-note-draft','A saved passage note.')
   click('book-save-note','book-note','A saved passage note.')
   click('book-excerpt','book-excerpt-text','needle final target')
   audit=page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const library=await openLibrary();try{return {backend:library.backend,stored:await library.read('books.json',null,64*1024*1024)};}finally{library.close?.();}}""")
   assert audit['backend']==a.storage,audit['backend']
   report['actualBackend']=audit['backend'];stored=audit['stored']
   assert len(stored['excerpts'])==1
   assert stored['excerpts'][0]['text']=='needle final target'
   assert stored['excerpts'][0]['revision']==stored['shelf'][0]['context']
   assert stored['excerpts'][0]['revision']!=stored['shelf'][0]['revision']
   report['excerpt']={'text':stored['excerpts'][0]['text'],'revision':stored['excerpts'][0]['revision']}
   if a.sharing:
    report['scope']='actual packaged formal Web Rune canvas Books→reviewed Board→Files complete source export'
    click('nav-apps','provider-books_collect-status','Not allowed')
    click('provider-books_collect-allow','provider-books_collect-confirm')
    click('provider-books_collect-confirm','provider-books_collect-status','Allowed')
    click('nav-books','book-collect')
    if a.faults:
     fault('read');click('book-collect','book-sharing-review-needed');restore_fault('read')
     denied=audit_access();assert denied['policy']['rules']['books_collect']['grant'] is not None
     assert denied['board'] is None or denied['board']==[]
     click('nav-apps','provider-access-error');page.screenshot(path=a.out/'connection-read-failure.png')
     click('provider-access-retry','provider-books_collect-status','Allowed')
     click('nav-books','book-collect')
    click('book-collect','board-title',stored['excerpts'][0]['title'])
    click('board-excerpt-read','board-excerpt-text','needle final target')
    if a.review_save:
     click('nav-apps','provider-save-status','Allowed')
     click('provider-save-revoke','provider-save-status','Not allowed')
     assert audit_access()['policy']['rules']['save']['grant'] is None
     assert audit_access()['policy']['rules']['books_collect']['grant'] is not None
     click('nav-board','board-excerpt-text','needle final target')
     _,disabled_xy=point('save-as');page.mouse.click(*disabled_xy)
     page.evaluate("()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))")
     no_picker=page.evaluate("snapshot=>{const stack=[JSON.parse(snapshot(true)).gcp?.root];while(stack.length){const node=stack.pop();if(!node)continue;if(node.id==='picker-title')return false;stack.push(...(node.children||[]));}return true;}",snapshot)
     assert no_picker and audit_access()['exported'] is None
     page.screenshot(path=a.out/'save-denied.png')
     click('nav-apps','provider-save-status','Not allowed')
     click('provider-save-allow','provider-save-confirm')
     click('provider-save-confirm','provider-save-status','Allowed')
     assert audit_access()['policy']['rules']['save']['grant'] is not None
     click('nav-board','board-excerpt-text','needle final target')
    click('save-as','picker-title',stored['excerpts'][0]['title'])
    click('save-documents','file-receipt-toggle')
    assert json.loads(node('file-receipt')['value'])['status']=='saved'
    source_audit=page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const library=await openLibrary();try{
      const intent=await library.read('last-save.json');const board=await library.read('board.json');const access=await library.read('builtin-access.json');
      const bytes=await library.contents(intent.result.file,intent.bytes);return {board,access,intent,text:new TextDecoder().decode(bytes)};
    }finally{library.close?.();}}""")
    excerpt=stored['excerpts'][0]
    expected=excerpt['text']+'\n\n— '+excerpt['title']+' · '+excerpt['chapter']+' · passage '+str(excerpt['passage'])+'\nSource revision: '+excerpt['revision']+'\n'
    assert source_audit['text']==expected,source_audit
    assert source_audit['intent']['result']['sha256']==hashlib.sha256(expected.encode()).hexdigest()
    assert source_audit['board']['version']==2 and len(source_audit['board']['entries'])==1
    assert source_audit['board']['entries'][0]['snapshot']=={k:excerpt[k] for k in ['title','chapter','passage','revision','text']}
    report['sourceExport']=source_audit
    page.screenshot(path=a.out/'source-export.png')
    click('nav-apps','provider-books_collect-status','Allowed')
    if a.faults:
     fault('write');click('provider-books_collect-revoke','provider-access-error');restore_fault('write')
     unchanged=audit_access();assert unchanged['policy']['rules']['books_collect']['grant'] is not None
     assert unchanged['board']==source_audit['board'];page.screenshot(path=a.out/'connection-write-failure.png')
     click('provider-access-retry','provider-books_collect-status','Allowed')
    click('provider-books_collect-revoke','provider-books_collect-status','Not allowed')
    if a.faults:
     before_confirm=audit_access();assert before_confirm['policy']['rules']['books_collect']['grant'] is None
     click('provider-books_collect-allow','provider-books_collect-confirm')
     fault('write');click('provider-books_collect-confirm','provider-access-error');restore_fault('confirm-write')
     failed_confirm=audit_access();assert failed_confirm['policy']['rules']['books_collect']['grant'] is None
     assert failed_confirm['board']==source_audit['board'] and failed_confirm['exported']==expected
     page.screenshot(path=a.out/'connection-confirm-write-failure.png')
     click('provider-access-retry','provider-books_collect-status','Not allowed')
     assert audit_access()['policy']['rules']['books_collect']['grant'] is None
     click('provider-books_collect-allow','provider-books_collect-confirm')
     click('provider-books_collect-confirm','provider-books_collect-status','Allowed')
     click('provider-books_collect-revoke','provider-books_collect-status','Not allowed')
    click('nav-board','board-excerpt-text','needle final target')
    click('nav-books','book-note','A saved passage note.')
   page.screenshot(path=a.out/'books-note-and-excerpt.png')
   if a.trace_input:report['initialInputTrace']=page.evaluate('()=>window.__inputTrace || []')
   report['phase']='reload';page.reload();snapshot=boot()
   click('nav-books','book-note','A saved passage note.');node('book-highlight','Clear highlight');node('book-passage','needle final target');node('book-excerpt-text','needle final target')
   if a.sharing:
    click('book-remove','book-remove-confirm')
    click('book-remove-confirm','book-status','removed')
    click('nav-board','board-title',stored['excerpts'][0]['title'])
    click('board-excerpt-read','board-excerpt-text','needle final target')
    retained=page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const library=await openLibrary();try{
      const books=await library.read('books.json');const intent=await library.read('last-save.json');return {shelf:books.shelf.length,excerpt:books.excerpts[0],text:new TextDecoder().decode(await library.contents(intent.result.file,intent.bytes))};
    }finally{library.close?.();}}""")
    assert retained['shelf']==0 and retained['excerpt']==stored['excerpts'][0]
    assert retained['text']==expected
    report['afterSourceRemoval']=retained
   page.screenshot(path=a.out/'reopened.png')
   assert not report['errors'],report['errors'];report['passed']=True
  except Exception:
   page.screenshot(path=a.out/'first-failure.png');report['passed']=False;raise
  finally:
   if a.trace_input:report['inputTrace']=page.evaluate('()=>window.__inputTrace || []')
   (a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');context.close()
print('PASS',a.storage,'formal plain TXT Books',len(report['steps']),'canvas interactions')
