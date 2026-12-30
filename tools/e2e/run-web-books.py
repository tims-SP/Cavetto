#!/usr/bin/env python3
"""Actual packaged Web Books canvas flow. Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md."""
import argparse,hashlib,json,runpy,tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser();p.add_argument('--site',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--sharing',action='store_true');p.add_argument('--faults',action='store_true');p.add_argument('--rapid',action='store_true');p.add_argument('--review-save',action='store_true');p.add_argument('--long-source',action='store_true');p.add_argument('--trace-input',action='store_true');p.add_argument('--storage',choices=['OPFS','IndexedDB'],default='OPFS');p.add_argument('--stale-edit',action='store_true',help="Queue a real edit and click from the same frame, then retry manually")
a=p.parse_args()
# Both branches exercise a shared Board excerpt. Never report a plain TXT
# run as coverage of a requested fault or save-policy review.
a.sharing = a.sharing or a.faults or a.review_save
if a.rapid and a.stale_edit:p.error("Use one timing condition at a time")
a.out.mkdir(parents=True,exist_ok=False)
ROOT=Path(__file__).resolve().parents[2]
product=runpy.run_path(str(ROOT/'tools/e2e/run-web-product.py'))
report={'scope':'actual packaged formal Web Rune canvas; plain TXT Books search, annotations and source excerpt persistence','storage':a.storage,'steps':[],'errors':[],'phase':'startup'}
report['assets']={name:hashlib.sha256((a.site/name).read_bytes()).hexdigest() for name in ['cavetto-foundation.js','apps/books.js.json','apps/file-manager.js.json','pkg/cavetto_rune_web_host_bg.wasm']}
source_text=('Complete Unicode source 甲乙 😀 é. '*550+'needle final target') if a.long_source else 'needle final target'
source_excerpt=source_text
book=('Plain acceptance\n\n'+'\n\n'.join('Passage '+str(i) for i in range(24))+'\n\n'+source_text+'\n').encode()
report['inputSourceLineBytes']=len(source_text.encode())
with sync_playwright() as pw, tempfile.TemporaryDirectory(prefix='cavetto-profile-') as profile:
 with product['serve'](a.site,[]) as origin:
  context=pw.chromium.launch_persistent_context(profile,executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1500})
  if a.storage=='IndexedDB':context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined});")
  if a.trace_input:
   context.add_init_script("""(()=>{
    if(!['http:','https:'].includes(location.protocol))return;
    window.__inputTrace=[];
    const points=new Map();
    // Record the intended target before local resolution can reject the input.
    window.__bookCapture=id=>{
      if(!window.__bookPoint||points.has(id))return;
      points.set(id,window.__bookPoint);
      window.__bookPoint=undefined;
    };
    import('/cavetto-spidermonkey.js').then(({SpiderMonkeyWorker})=>{
      const original=SpiderMonkeyWorker.prototype.postMessage;
      SpiderMonkeyWorker.prototype.postMessage=function(command){
        if(!this.__traceAttached){
          this.__traceAttached=true;
          const callback=this.onmessage;
          this.onmessage=event=>{
            if(event.data?.type==='cmd_result'){
              const {id,ok,error}=event.data;
              const result={type:'result',id,ok,error};
              if(points.has(id))result.point=points.get(id);
              window.__inputTrace.push(result);
              points.delete(id);
            }
            return callback?.(event);
          };
        }
        if(command.resolveInput){
          window.__bookCapture(command.id);
          const resolve=command.resolveInput;
          command.resolveInput=()=>{
            const events=resolve();
            window.__inputTrace.push({type:'input',id:command.id,events:events.map(({public_id,event_type,scene_revision})=>({public_id,event_type,scene_revision}))});
            return events;
          };
        }
        return original.call(this,command);
      };
    });
   })();""")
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
   for attempt in range(48 if a.long_source else 1):
    v=node(key);b=v['bounds'];xy=[b['x']+b['width']/2,b['y']+b['height']/2]
    if 0<=xy[0]<1400 and 0<=xy[1]<1500:
     trace=dict(key=key,sceneRevision=v['revision'],frame=v['frame']) if a.trace_input else None
     assert page.evaluate("""([x,y,point])=>{
       if(point)window.__bookPoint=point;
       return document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]');
     }""",[*xy,trace]),(key,xy)
     return v,xy
    if not a.long_source:break
    before=page.evaluate('snapshot=>JSON.parse(snapshot(true)).frameSeq',snapshot)
    page.mouse.move(1100,1000);page.mouse.wheel(0,max(-1400,min(1400,xy[1]-750)))
    page.wait_for_function('({snapshot,before})=>JSON.parse(snapshot(true)).frameSeq>before',arg={'snapshot':snapshot,'before':before},timeout=10000)
    report.setdefault('scrolls',[]).append({'target':key,'beforeY':xy[1]})
   raise AssertionError((key,xy,'could not reveal with real wheel'))
  def click(key,target,text=''):
   report['phase']=key;before,xy=point(key);page.mouse.click(*xy);after=node(target,text,before['revision'])
   assert after['frame']>=before['frame'];report['steps'].append({'action':key,'result':target,'name':after['name'],'frame':after['frame']});return after
  def select(key,filename,data,target,text):
   report['phase']=key
   with page.expect_file_chooser() as chooser:
    before,xy=point(key);page.mouse.click(*xy)
   chooser.value.set_files({'name':filename,'mimeType':'application/octet-stream','buffer':data})
   result=node(target,text,before['revision']);report['steps'].append({'action':key,'result':target,'name':result['name']});return result
  def stale_edit(field,button,value):
   # Hold the two genuine DOM commands at the queue boundary. Release their
   # original handles in order, without changing a revision, event or reply.
   page.evaluate('''async () => {
    const {SpiderMonkeyWorker} = await import('/cavetto-spidermonkey.js');
    const proto = SpiderMonkeyWorker.prototype, post = proto.postMessage, held = [];
    proto.postMessage = function(command) {
      if (!command.resolveInput) return post.call(this, command);
      window.__bookCapture?.(command.id);
      held.push(() => post.call(this, command));
    };
    window.releaseEditPair = () => {
      proto.postMessage = post;
      delete window.releaseEditPair;
      for (const deliver of held) deliver();
      return held.length;
    };
   }''')
   before,xy=point(field)
   page.mouse.click(*xy);page.keyboard.press('Control+A');page.keyboard.insert_text(value)
   prior,xy=point(button);assert prior['revision']==before['revision']
   page.mouse.click(*xy)
   assert page.evaluate('releaseEditPair()')==2
   notice=page.locator('#notice span')
   notice.wait_for(timeout=12000)
   assert 'was not applied' in notice.inner_text() and 'try again' in notice.inner_text(),notice.inner_text()
   current=node(field,'',before['revision'])
   assert current['value']==value,current
   assert node(button)['revision']==current['revision']
   if button=='book-find-text':assert not node('book-text-matches')['name']
   if button=='book-save-note':
    assert node('book-note-unsaved')['name']=='Unsaved note changes'
    assert node('book-status')['name']=='Earlier annotation saved. This note has unsaved edits.'
    saved=page.evaluate('''async()=>{const lib=await (await import('/cavetto-foundation.js')).openLibrary();
      try{return await lib.read('books.json',null,64*1024*1024);}finally{lib.close?.();}}''')
    assert value not in json.dumps(saved),saved
   page.screenshot(path=a.out/(field+'-retained.png'))
   report.setdefault('rejected',[]).append({'field':field,'prior':before['revision'],'now':current['revision'],'notice':notice.inner_text()})
   page.locator('#notice button').click()
   assert notice.is_hidden()
  def fill(key,value):
   if a.stale_edit:
    stale_edit(key,{'book-text-search':'book-find-text','book-note-draft':'book-save-note'}[key],value)
    return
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
  def read_board_snapshot():
   first=click('board-excerpt-read','board-excerpt-text')
   pieces=[first['name']]
   while len(''.join(pieces))<len(source_excerpt):
    part=click('board-excerpt-next','board-excerpt-text')
    assert part['name'],"empty source fragment";pieces.append(part['name'])
    assert len(pieces)<40,"fragment loop exceeded existing bounded source budget"
   assert ''.join(pieces)==source_excerpt
   if len(source_excerpt.encode())>16384:assert len(pieces)>1
   report.setdefault('completeSourceReads',[]).append({'parts':len(pieces),'bytes':len(source_excerpt.encode()),'sha256':hashlib.sha256(source_excerpt.encode()).hexdigest()})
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
   click('book-edit-note','book-note-draft')
   if not a.rapid and not a.stale_edit:
    # Keep the same editor open across two confirmed saves.
    fill('book-note-draft','First version.')
    click('book-save-note','book-note','First version.')
   fill('book-note-draft','A saved passage note.')
   click('book-save-note','book-note','A saved passage note.')
   click('book-excerpt','book-excerpt-text','needle final target')
   audit=page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const library=await openLibrary();try{return {backend:library.backend,stored:await library.read('books.json',null,64*1024*1024)};}finally{library.close?.();}}""")
   assert audit['backend']==a.storage,audit['backend']
   report['actualBackend']=audit['backend'];stored=audit['stored']
   record=stored['shelf'][0]
   position=str(stored['positions'][record['id']])
   assert stored['annotations'][record['context']][position]=={'note':'A saved passage note.','highlight':True}
   assert len(stored['excerpts'])==1
   if a.long_source:
    parts=record['passages'];assert ''.join(parts[25:])==source_text
    assert len(parts)>26 and all(len(part.encode())<=900 for part in parts)
    selected_position=stored['positions'][record['id']];assert selected_position>=16
    assert sum('needle final target' in part for part in parts)==1
    source_excerpt=parts[selected_position]
    report['longInputPreservation']={'selectedPassage':selected_position+1,'bytes':len(source_text.encode()),'sourcePassages':len(parts)-25,'selectedBytes':len(source_excerpt.encode()),'sha256':hashlib.sha256(''.join(parts[25:]).encode()).hexdigest()}
   assert stored['excerpts'][0]['text']==source_excerpt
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
    read_board_snapshot()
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
    exported_digest=hashlib.sha256(expected.encode()).hexdigest()
    assert source_audit['intent']['result']['sha256']==exported_digest
    exported_path='Documents/excerpt-'+exported_digest[:16]+'.txt'
    assert source_audit['intent']['result']['file']==exported_path
    assert json.loads(node('file-receipt')['value'])['file']==exported_path
    node('file-list',exported_path)
    assert click('file-receipt-toggle','file-receipt-path',exported_path)['name']==exported_path
    assert click('file-receipt-locate','file-list',exported_path)['name']==exported_path
    assert node('file-search')['value']==exported_path
    assert source_audit['board']['version']==2 and len(source_audit['board']['entries'])==1
    assert source_audit['board']['entries'][0]['snapshot']=={k:excerpt[k] for k in ['title','chapter','passage','revision','text']}
    report['sourceExport']=source_audit
    page.screenshot(path=a.out/'source-export.png')
    click('nav-apps','provider-books_collect-status','Allowed')
    if a.faults:
     fault('write');click('provider-books_collect-revoke','provider-revoke-failed','Connections are paused');restore_fault('write')
     unchanged=audit_access();assert unchanged['policy']['rules']['books_collect']['grant'] is not None
     assert unchanged['board']==source_audit['board'];page.screenshot(path=a.out/'connection-write-failure.png')
     # The durable denial must override the old grant, including after restart.
     denial=page.evaluate('''async()=>{
       const lib=await (await import('/cavetto-foundation.js')).openLibrary();
       try{return await lib.read('builtin-denial-intent.json');}finally{lib.close?.();}
     }''')
     assert 'books_collect' in denial['denied']
     node('provider-books_collect-status','Not allowed')
     page.reload();snapshot=boot()
     click('nav-apps','provider-revoke-failed','Connections are paused')
     node('provider-books_collect-status','Not allowed')
     assert audit_access()['policy']==unchanged['policy']
     report['reopenedPendingRevocation']=True
    click('provider-books_collect-revoke','provider-books_collect-status','Not allowed')
    if a.faults:
     node('provider-books_collect-allow')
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
     # A reopened Board starts with no expanded source.
     click('nav-board','board-title',stored['excerpts'][0]['title'])
     read_board_snapshot()
    else:
     click('nav-board','board-excerpt-text','needle final target')
    click('nav-books','book-note','A saved passage note.')
   page.screenshot(path=a.out/'books-note-and-excerpt.png')
   if a.stale_edit:assert len(report['rejected'])==2
   if a.trace_input:report['initialInputTrace']=page.evaluate('()=>window.__inputTrace || []')
   report['phase']='reload';page.reload();snapshot=boot()
   click('nav-books','book-note','A saved passage note.');node('book-highlight','Clear highlight');node('book-passage','needle final target');node('book-excerpt-text','needle final target')
   if a.sharing:
    click('book-remove','book-remove-confirm')
    click('book-remove-confirm','book-status','removed')
    click('nav-board','board-title',stored['excerpts'][0]['title'])
    read_board_snapshot()
    retained=page.evaluate("""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const library=await openLibrary();try{
      const books=await library.read('books.json');const intent=await library.read('last-save.json');return {shelf:books.shelf.length,excerpt:books.excerpts[0],text:new TextDecoder().decode(await library.contents(intent.result.file,intent.bytes))};
    }finally{library.close?.();}}""")
    assert retained['shelf']==0 and retained['excerpt']==stored['excerpts'][0]
    assert retained['text']==expected
    report['afterSourceRemoval']=retained
    # Retrieve the actual Board copy after removing its original publication.
    click('nav-books','book-exports')
    click('book-exports','book-source-pick-0',exported_path)
    click('book-source-pick-0','book-candidate',exported_path)
    click('book-import','book-status','Book imported')
    page.reload();snapshot=boot()
    click('nav-books','book-passage',source_excerpt[:20])
    library=page.evaluate('''async()=>{
      const lib=await (await import('/cavetto-foundation.js')).openLibrary();
      try{return await lib.read('books.json',null,64*1024*1024);}finally{lib.close?.();}
    }''')
    assert len(library['shelf'])==1 and library['excerpts']==stored['excerpts']
    copy=library['shelf'][0]
    assert copy['name']==exported_path and copy['revision']==exported_digest
    assert library['current']==copy['id'] and copy['id']!=stored['shelf'][0]['id']
    report['retrievedBoardCopy']={'file':copy['name'],'sha256':copy['revision']}
   page.screenshot(path=a.out/'reopened.png')
   if a.faults:
    assert report['reopenedPendingRevocation']
    assert [entry['kind'] for entry in report['faults']]==['read','write','confirm-write']
   assert not report['errors'],report['errors'];report['passed']=True
  except Exception:
   page.screenshot(path=a.out/'first-failure.png');report['passed']=False;raise
  finally:
   if a.trace_input:report['inputTrace']=page.evaluate('()=>window.__inputTrace || []')
   (a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');context.close()
print('PASS',a.storage,'formal plain TXT Books',len(report['steps']),'canvas interactions')
