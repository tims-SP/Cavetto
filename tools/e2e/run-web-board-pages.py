#!/usr/bin/env python3
"""Spec: docs/product/features/FTR-ECO-003-article-save.md.
Reach a legal >120KiB Native metadata shape via normal RSS selection/Collect; never seed storage.
The standalone Web test verifies app-owned pages, not a claim that its prior limit was 120KiB.
"""
import argparse,hashlib,json,runpy,tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser();p.add_argument('--site',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--storage',choices=['OPFS','IndexedDB'],default='OPFS')
p.add_argument('--chromium',type=Path,default=Path('/usr/bin/chromium'))
p.add_argument('--profile-root',type=Path)
a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
profile_root=a.profile_root or a.out/'browser-profiles';profile_root.mkdir(parents=True,exist_ok=True)
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
titles=[f'Entry {i:02d} '+ '甲'*(1024-len(f'Entry {i:02d} ')) for i in range(64)]
rss=('<rss version="2.0"><channel><title>Board pages</title>'+''.join(f'<item><guid>entry-{i}</guid><title>{title}</title><description>Body {i}</description></item>' for i,title in enumerate(titles))+'</channel></rss>').encode()
assert len(rss)<2*1024*1024 and all(len(title)==1024 for title in titles)
report={'scope':'normal 64-article RSS; collect 40 actual references; real app-owned list pages and minimum title disclosure','storage':a.storage,'steps':[],'errors':[],'phase':'startup','rssBytes':len(rss)}
OBSERVER=r'''(()=>{
 const buffers=new WeakMap(),post=Worker.prototype.postMessage,store=Atomics.store;
 window.__boardPages={states:[],contexts:[],chunks:[],errors:[]};
 Worker.prototype.postMessage=function(data,...rest){try{if(data?.mailbox&&JSON.parse(data.boot?.manifest||'{}').artifact_id==='staging-board:release')buffers.set(data.mailbox,{phase:'',input:'',ids:[]});}catch(error){window.__boardPages.errors.push(error.name);}return post.call(this,data,...rest);};
 Atomics.store=function(view,index,value){const state=buffers.get(view.buffer);if(state&&index===0&&value>0){try{
  const payload=JSON.parse(new TextDecoder().decode(new Uint8Array(view.buffer,4,value).slice())),message=payload.message;
  if(message?.type==='state'&&message.value?.view)window.__boardPages.states.push({bytes:value,rows:message.value.items.length,total:message.value.view.total,selected:message.value.view.selected?.id});
  if(message?.type==='board_document'){
   const item=message.value;
   if(item.op==='begin'){state.phase='document';state.input='';state.ids=[];state.missing=item.snapshot==='missing';}
   if(item.op==='view'||item.op==='change'){state.phase=item.op;state.input='';}
   if(item.op==='chunk'){state.input+=item.text;window.__boardPages.chunks.push(new TextEncoder().encode(item.text).length);}
   if(item.op==='finish'){
    if(state.phase==='document'){const document=state.missing?[]:JSON.parse(state.input);state.ids=Array.isArray(document)?document:document.entries.filter(entry=>entry.kind==='article').map(entry=>entry.id);}
    if(state.phase==='view'){const request=JSON.parse(state.input),ids=request.context.articles.map(article=>article.id);window.__boardPages.contexts.push({owned:state.ids,disclosed:ids,allOwned:ids.every(id=>state.ids.includes(id))});}
   }
  }
 }catch(error){window.__boardPages.errors.push(error.name);}}return store.call(Atomics,view,index,value);};
})();'''
with sync_playwright() as pw,tempfile.TemporaryDirectory(dir=profile_root) as profile,product['serve'](a.site,[]) as origin:
 c=pw.chromium.launch_persistent_context(profile,executable_path=str(a.chromium),viewport={'width':1400,'height':1500});c.add_init_script(OBSERVER)
 if a.storage=='IndexedDB':c.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined});")
 page=c.new_page();page.on('pageerror',lambda e:report['errors'].append(str(e)))
 for other in c.pages:
  if other!=page:other.close()
 def boot():
  page.wait_for_function('()=>startup.hidden || !retry.hidden',timeout=70000);assert page.locator('#startup').is_hidden(),page.locator('#status').inner_text()
  return page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
 def node(key,text='',after=0):
  h=page.wait_for_function(product['LOOKUP'],arg={'snapshot':snapshot,'id':key,'text':text,'after':after},timeout=20000)
  try:return h.json_value()
  finally:h.dispose()
 def point(key):
  for attempt in range(30):
   item=node(key);b=item['bounds'];xy=[b['x']+b['width']/2,b['y']+b['height']/2]
   if 0<xy[0]<1400 and (0 if key.startswith('nav-') else 120)<xy[1]<1450:
    assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy);return item,xy
   before=page.evaluate('snapshot=>JSON.parse(snapshot(true)).frameSeq',snapshot);page.mouse.move(1100,1000);page.mouse.wheel(0,max(-1000,min(1000,xy[1]-750)))
   page.wait_for_function('({snapshot,before})=>JSON.parse(snapshot(true)).frameSeq>before',arg={'snapshot':snapshot,'before':before},timeout=10000)
  raise AssertionError((key,'not revealed by real scroll'))
 def click(key,target,text=''):
  report['phase']=key;before,xy=point(key);page.mouse.click(*xy);after=node(target,text,before['revision']);report['steps'].append({'action':key,'target':target,'frame':after['frame']});return after
 def fill(value):
  before,xy=point('board-search');page.mouse.click(*xy);page.keyboard.press('Control+A');page.keyboard.insert_text(value)
  page.wait_for_function("({snapshot,after,value})=>{const s=JSON.parse(snapshot(true));if(s.sceneRevision<=after)return false;const stack=[s.gcp?.root];while(stack.length){const n=stack.pop();if(!n)continue;if(n.id==='board-search'&&n.value===value)return true;stack.push(...(n.children||[]));}return false;}",arg={'snapshot':snapshot,'after':before['revision'],'value':value},timeout=20000)
 def audit():
  return page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const l=await openLibrary();try{const board=await l.read('board.json'),source=await l.read('reader-source.json');const labels=new Map(source.records.map(record=>[record.reader.id,record.reader.title]));const old={items:board.entries.map(entry=>({id:entry.id,title:labels.get(entry.id)||'Article unavailable',canRead:labels.has(entry.id)}))};return {backend:l.backend,board,records:source.records,nativeAllAtOnceBytes:new TextEncoder().encode(JSON.stringify(old)).length};}finally{l.close?.();}}""")
 try:
  page.goto(origin);snapshot=boot();report['browser']=c.browser.version
  click('nav-reader','reader-source-menu');click('reader-source-menu','reader-open-feed')
  with page.expect_file_chooser() as chooser:before,xy=point('reader-open-feed');page.mouse.click(*xy)
  chooser.value.set_files({'name':'large-titles.xml','mimeType':'application/xml','buffer':rss});node('reader-feed-status','Local feed saved',before['revision']);click('reader-source-menu','article-title','Entry 00')
  for index in range(40):
   click('collect','board-title',f'Entry {index:02d} ')
   if index<39:click('nav-reader','article-title',f'Entry {index:02d} ');click('article-next','article-title',f'Entry {index+1:02d} ')
  stored=audit();assert stored['backend']==a.storage and len(stored['board']['entries'])==40 and len(stored['records'])==64
  assert stored['nativeAllAtOnceBytes']>120*1024;report['nativeAllAtOnceBytes']=stored['nativeAllAtOnceBytes'];report['boardBytes']=len(json.dumps(stored['board'],ensure_ascii=False,separators=(',',':')).encode())
  click('board-titles','board-list-next');click('board-list-next','board-title','Entry 39')
  page.wait_for_function("snapshot=>{const stack=[JSON.parse(snapshot(true)).gcp?.root];while(stack.length){const n=stack.pop();if(!n)continue;if(n.id==='board-list-next'&&n.states?.focused)return true;stack.push(...(n.children||[]));}return false;}",arg=snapshot,timeout=15000)
  target=next(record for record in stored['records'] if record['reader']['title'].startswith('Entry 35 '))
  click('board-pick-'+target['reader']['id'],'board-title','Entry 35');click('board-remove','board-title','Entry 34')
  fill('Entry 03 ');node('board-list-count','Matches · 1');node('board-title','Entry 34')
  wanted=next(record for record in stored['records'] if record['reader']['title'].startswith('Entry 03 '));click('board-pick-'+wanted['reader']['id'],'board-title','Entry 03')
  click('save-as','picker-title','Entry 03');click('save-documents','file-receipt-toggle')
  proof=page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const l=await openLibrary();try{const intent=await l.read('last-save.json');return {intent,text:new TextDecoder().decode(await l.contents(intent.result.file,intent.bytes))};}finally{l.close?.();}}""")
  assert proof['intent']['result']['status']=='saved' and proof['text']==wanted['text'];assert proof['intent']['result']['sha256']==hashlib.sha256(wanted['text'].encode()).hexdigest();report['export']=proof['intent']
  observed=page.evaluate('()=>window.__boardPages');assert not observed['errors'] and observed['contexts'] and observed['states']
  assert all(item['allOwned'] for item in observed['contexts']);assert max(len(item['disclosed']) for item in observed['contexts'])==40<64
  assert all(item['rows']<=4 and item['bytes']<120*1024 for item in observed['states']);assert max(observed['chunks'])<=16384;report['observed']=observed
  assert not report['errors'];report['passed']=True;page.screenshot(path=a.out/'saved-selected-row.png')
 except Exception:
  report['passed']=False;page.screenshot(path=a.out/'first-failure.png');raise
 finally:
  report['latestObserved']=page.evaluate('()=>window.__boardPages || null');(a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');c.close()
print('PASS',a.storage,'legal large collection with real pages, global query, focus, deletion, export and minimum disclosure')
