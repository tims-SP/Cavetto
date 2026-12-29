"""Exercise release application modules and real browser stores without a packaged Rune site."""
import ast, json, sys, hashlib
from pathlib import Path
from playwright.sync_api import sync_playwright
root=Path(__file__).resolve().parents[2]
backend, wire, trial=sys.argv[1:]
apps=Path(wire).resolve()
assert backend in ('OPFS','IndexedDB')
profile=Path(trial).resolve()
profile.mkdir(mode=0o700)
pins=json.loads((apps/'pins.json').read_text())
coordinator=(root/'platforms/web/cavetto-foundation.js').read_bytes()
print('coordinator sha256',hashlib.sha256(coordinator).hexdigest(),'release pins',pins,flush=True)
origin='http://127.0.0.1/'
def serve(route):
 url=route.request.url
 if url==origin:route.fulfill(content_type='text/html',body='<!doctype html><body></body>')
 elif url.startswith(origin+'cavetto-') and '/' not in url[len(origin):] and url.endswith('.js'):
  route.fulfill(content_type='text/javascript',path=root/'platforms/web'/url[len(origin):])
 elif url.startswith(origin+'apps/') and url.split('/')[-1][:-5] in pins:
  route.fulfill(content_type='application/json',path=apps/url.split('/')[-1])
 else:route.abort()
cache=next(ast.literal_eval(n.value) for n in ast.parse((root/'tools/e2e/run-web-cache-cleanup.py').read_text()).body if isinstance(n,ast.Assign) and n.targets[0].id=='SCENARIO')
bridge = (cache[cache.index('  const states ='):cache.index('  const host =')]
    .replace('initial:result(),', 'fitsMailbox:()=>true, initial:result(),')
    .replace('batches.push(JSON.parse(raw))', 'capture(index,batches,JSON.parse(raw))')
    .replace('eventType:"click"', 'eventType:event.event_type,value:event.value,inputEpoch:event.input_epoch'))
scenario="""async ({pins,backend,item})=>{
 const {foundation,openLibrary}=await import('/cavetto-foundation.js');
 const check=(ok,msg)=>{if(!ok)throw Error(msg)};
 const writes=[];
 function record(path){
   if(String(path).endsWith('last-save.json')||String(path).endsWith('.txt')||String(path).endsWith('board-edits.json'))writes.push(path);
 }
 if(backend==='OPFS'){
   const proto=FileSystemFileHandle.prototype,create=proto.createWritable;
   proto.createWritable=function(...args){record(this.name);return create.apply(this,args)};
   const dir=FileSystemDirectoryHandle.prototype;
   const remove=dir.removeEntry,get=dir.getFileHandle,move=proto.move;
   dir.getFileHandle=function(name,options){if(options?.create)record(name);return get.call(this,name,options)};
   if(move)proto.move=function(...args){record(args.at(-1));return move.apply(this,args)};
   dir.removeEntry=function(name,...args){record(name);return remove.call(this,name,...args)};
 }else{
   for(const method of ['put','add','delete']){
     const proto=IDBObjectStore.prototype,orig=proto[method];
     proto[method]=function(value,key){record(method==='delete'?value:key);return orig.apply(this,arguments)};
   }
 }
 const lib=await openLibrary();
 check(lib.backend===backend,'backend');
 const surfaces=Array.from({length:8},()=>new Map());
 const nodes=surfaces[0];
 function capture(index,batches,batch){
  batches.push(batch);
  const nodes=surfaces[index];
  for(const [op,id,key,val,data] of batch){
   if(op==='create')nodes.set(id,{text:data||''});
   if(op==='insert')nodes.get(key).parent=id;
   if(op==='remove')nodes.get(key).parent=null;
   if(op==='attr'&&key==='id')nodes.get(id).name=val;
   if(op==='attr'&&key==='value')nodes.get(id).value=val;
   if(op==='event'&&key==='click')nodes.get(id).click=val;
   if(op==='text')nodes.get(id).text=key;
  }
 }
 function visible(id,nodes=surfaces[0]){
  while(id&&id!==1)id=nodes.get(id)?.parent;
  return id===1;
 }
 function controls(){
  const ui={};
  for(const [id,n] of nodes)if(visible(id)&&n.name?.startsWith('provider-')){
    const text=[...nodes.values()].filter(a=>a.parent===id).map(a=>a.text).join('');
    ui[n.name]=n.click?'button':text;
  }
  return ui;
 }
 """+bridge+"""
 let expire=false;
 window.expireNextBoardView=()=>{expire=true};
 function transport(b,i){
  if(i===2){
   const vm=open(b,i);
   return {...vm, async dispatch(input){
     // Delay one Board document across two bounded turns. The total exceeds
     // the coordinator's 5 s deadline before it can authorize the edit.
     const op=input.message?.type==='board_document'&&input.message.value.op;
     if(expire&&(op==='begin'||op==='chunk')){
       if(op==='chunk')expire=false;
       await new Promise(resolve=>setTimeout(resolve,2600));
     }
     return vm.dispatch(input);
   }};
  }
  if(i!==5&&i!==7)return open(b,i);
  const empty=()=>({revision:1,batches:[],nodes:1});
  return {initial:empty(),dispatch:empty,close(){},fitsMailbox:()=>true};
 }
 async function bundle(name){
  if(!pins[name]){
   check(['images.js','video.js'].includes(name),'missing '+name);
   return {manifest:JSON.stringify({artifact_id:name.slice(0,-3)+':release'})};
  }
  const response=await fetch('/apps/'+name+'.json',{integrity:pins[name],credentials:'omit',redirect:'error'});
  const {source,manifest}=await response.json();
  const raw=await crypto.subtle.digest('SHA-256',new TextEncoder().encode(source));
  check([...new Uint8Array(raw)].map(b=>b.toString(16).padStart(2,'0')).join('')===JSON.parse(manifest).artifact_digest,'release mismatch');
  return {source,manifest,builtinIntegrity:pins[name]};
 }
 // The chooser and parser are fixture boundaries. Feed selection, validation,
 // private storage and Editor session retirement still run in the coordinator.
 const localFiles={chooseLocalFile:()=>({result:Promise.resolve({file:{}}),cancel(){}}),
   readLocalFeed:async()=>({ok:true,text:'another source containing the same article'})};
 const host=await foundation({...await bundle('shell.js'),feed:[item],feedSource:'welcome'},transport,()=>{},()=>{},
   {bundle,boardArticleEdit:true,canSelectFeed:true,parseFeed:async()=>[item]},localFiles);
 let turn=host.initial;
 window.click=async id=>{
  check([...nodes].some(([k,n])=>n.name===id&&n.click&&visible(k)),'missing '+id+' '+JSON.stringify(controls()));
  turn=await host.dispatch([{scene_revision:turn.revision,target_node_id:1,phase:'target',event_type:'click',public_id:id}]);
 };
 window.audit=async()=>({ui:controls(),access:states[0].workspace.access,policy:await lib.read('builtin-access.json'),denial:await lib.read('builtin-denial-intent.json',null),revision:turn.revision});
 let inputEpoch=0;
 window.act=async ([owner,id,value])=>{
   const nodes=surfaces[owner];
   const node=[...nodes].find(([idKey,node])=>node.name===id&&visible(idKey,nodes));
   check(node,'unmounted control '+id);
   turn=await host.dispatch([{scene_revision:turn.revision,target_node_id:owner*2**32+node[0],phase:'target',
     event_type:value===undefined?'click':'input',public_id:id,...(value===undefined?{}:{value,input_epoch:++inputEpoch})}]);
 };
 window.boardState=async()=>{
   const nodes=surfaces[2];
   const ui=Object.fromEntries([...nodes].filter(([id,n])=>n.name?.startsWith('board-edit')&&visible(id,nodes))
     .map(([id,n])=>[n.name,n.value??[...nodes.values()].filter(x=>x.parent===id).map(x=>x.text).join('')]));
   return {ui, edit:states[2]?.articleEdit, access:await lib.read('board-edit-access.json',null),
     copies:await lib.read('board-edits.json',null), collection:await lib.read('board.json',null), writes:[...writes],
     builtin:await lib.read('builtin-access.json'), denial:await lib.read('builtin-denial-intent.json',null),
     files:await lib.list(), journal:await lib.read('last-save.json',null)};
 };
 window.finishFeedSelection=async()=>{
   const end=performance.now()+5000;
   while(states[1]?.feed?.pending){
     if(performance.now()>end)throw Error('feed selection timed out');
     await new Promise(r=>setTimeout(r,20));
     turn=await host.poll()||turn;
   }
   return states[1]?.feed;
 };
 window.armDraftFailure=()=>{
   const proto=backend==='OPFS'?FileSystemFileHandle.prototype:IDBObjectStore.prototype;
   const name=backend==='OPFS'?'createWritable':'put', original=proto[name];
   proto[name]=function(...args){
     const match=backend==='OPFS'?this.name==='board-edits.json':this.name==='state'&&String(args[1]).endsWith('/board-edits.json');
     if(match) {proto[name]=original;throw new DOMException('isolated write fault','QuotaExceededError');}
     return original.apply(this,args);
   };
 };
 window.detail=async()=>{
  const r=await audit(), save=r.policy.rules.save,files=await lib.list();
  const file='Documents/article-'+item.reader.id.slice(0,16)+'.txt';
  let data=null;
  if(files.includes(file))data=Array.from(new Uint8Array(await lib.readHome(file,262144)));
  return {revision:r.revision,generation:save.generation,grant:!!save.grant,denial:r.denial,ui:r.ui,status:states[0].status,
    files,receipt:states[3]?.receipt,task:states[3]?.task,picker:states[3]?.picker,active:host.saving(),
    writes,journal:await lib.read('last-save.json',null),board:await lib.read('board.json'),data};
 };
 window.settle=async()=>{
   const end=performance.now()+15000;
   while(host.saving()){
     if(performance.now()>end)throw Error('task timed out');
     await new Promise(r=>setTimeout(r,20));
     turn=await host.poll()||turn;
   }
 };
}"""

text="Autumn\n\nLeaves in the river.\n"
sha=hashlib.sha256(text.encode()).hexdigest()
assert sha=="fa8671d572d8eaa3a7b6b8e2b3c91ade94b2bb79fb22cc71850724aea1419023"
item=dict(text=text,reader=dict(title="Autumn",id=sha,pages=["Leaves in the river."]))
target='Documents/article-'+sha[:16]+'.txt'
expected=dict(status='saved',file=target,sha256=sha,bytes=len(text.encode()))

def exercise(browser):
 errors=[]
 def context():
  ctx=browser.launch_persistent_context(str(profile),executable_path='/usr/bin/chromium',service_workers='block',args=['--disable-background-networking'])
  print('Chromium',ctx.browser.version,backend,flush=True)
  ctx.route('**/*',serve)
  if backend=='IndexedDB':ctx.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
  return ctx
 def page(ctx):
  p=ctx.new_page()
  p.on('pageerror',lambda e:errors.append(str(e)))
  p.goto(origin)
  p.evaluate(scenario,dict(pins=pins,backend=backend,item=item))
  return p
 def act(p,owner,key,value=None):
  p.evaluate('arg=>act(arg)',[owner,key]+([value] if value is not None else []))
 def shell(p,key):p.evaluate('key=>click(key)',key)
 def board(p,label):
  r=p.evaluate('boardState()')
  print(label,r,flush=True)
  return r
 def open_board(p):
  shell(p,'nav-home')
  act(p,4,'nav-board')
 def approve(p):
  shell(p,'provider-board_edit-allow')
  shell(p,'provider-board_edit-confirm')
 ctx=context()
 try:
  a=page(ctx)
  act(a,4,'nav-reader')
  act(a,1,'collect')
  sealed=board(a,'default denied')
  assert not sealed.get('edit') and not sealed['copies'] and sealed['collection']
  b=page(ctx)
  shell(b,'nav-apps')
  approve(b)
  open_board(a)
  act(a,2,'board-edit')
  opened=board(a,'original in editor')
  assert opened['edit']['document']['revision'] is None and opened['edit']['document']['text']==text
  open_board(b)
  act(b,2,'board-edit')
  assert board(b,'B original')['edit']['document']['revision'] is None
  act(a,2,'board-edit-text','First private revision.')
  a.evaluate('armDraftFailure()')
  act(a,2,'board-edit-save')
  first_refusal=board(a,'first write rejected without a placeholder')
  assert first_refusal['copies'] is None and first_refusal['ui']['board-edit-text']=='First private revision.'
  assert first_refusal['edit']['document']['result']==dict(request=1,status='failed')
  act(a,2,'board-edit-save')
  first=board(a,'A committed')
  assert first['edit']['document']['result']==dict(request=2,status='saved')
  record=first['copies']['articles'][sha]
  assert record==dict(revision=first['edit']['document']['revision'],text='First private revision.')
  act(b,2,'board-edit-text','Second tab draft.')
  act(b,2,'board-edit-save')
  conflict=board(b,'B conflict retained')
  assert conflict['edit']['document']['result']==dict(request=1,status='conflict')
  assert conflict['ui']['board-edit-text']=='Second tab draft.' and conflict['copies']==first['copies']
  act(a,2,'board-edit-text','Keep my draft after write failure.')
  a.evaluate('armDraftFailure()')
  act(a,2,'board-edit-save')
  failure=board(a,'A write failure retained')
  assert failure['edit']['document']['result']==dict(request=3,status='failed')
  assert failure['ui']['board-edit-text']=='Keep my draft after write failure.' and failure['copies']==first['copies']
  shell(b,'nav-apps')
  shell(b,'provider-board_edit-revoke')
  revoked=board(b,'revoked')
  assert revoked['access']['binding'] is None and revoked['access']['generation']==first['access']['generation']+1
  approve(b)
  still=board(a,'reauthorized without replay')
  assert still['copies']==first['copies'] and still['access']['generation']==first['access']['generation']+2
  act(a,2,'board-edit-save')
  stale=board(a,'old confirmation rejected')
  assert 'board-edit-save' not in stale['ui'] and stale['copies']==first['copies']
  act(a,2,'board-edit')
  resumed=board(a,'new editor begins')
  assert resumed['edit']['document']['text']==record['text']
  assert resumed['edit']['document']['session']!=first['edit']['document']['session']
  act(a,2,'board-edit-text','Second private revision.')
  a.evaluate('expireNextBoardView()')
  act(a,2,'board-edit-save')
  expired=board(a,'expired view retained draft without a write')
  assert expired['edit']['document']['result']==dict(request=1,status='failed')
  assert expired['ui']['board-edit-text']=='Second private revision.'
  assert expired['copies']==resumed['copies'] and expired['writes']==resumed['writes']
  act(a,2,'board-edit-save')
  second=board(a,'new confirmation committed after retry')
  assert second['edit']['document']['result']==dict(request=2,status='saved') and second['copies']['articles'][sha]['text']=='Second private revision.'
  for key in ('collection','builtin','denial','files','journal'):
   assert second[key]==sealed[key],key
  shell(a,'nav-reader')
  act(a,1,'reader-source-menu')
  act(a,1,'reader-open-feed')
  feed=a.evaluate('finishFeedSelection()')
  assert feed['source']=='local' and feed['revision']==1
  open_board(a)
  source_changed=board(a,'same article from a new feed')
  assert source_changed['edit']['id']==sha and source_changed['edit']['grant']!=second['edit']['grant']
  assert 'document' not in source_changed['edit'] and source_changed['copies']==second['copies']
  act(a,2,'board-edit')
  copied=board(a,'new source editor loaded same private copy')
  assert copied['edit']['document']['session']!=second['edit']['document']['session']
  assert copied['edit']['document']['text']=='Second private revision.'
 finally:
  ctx.close()
 ctx=context()
 try:
  a=page(ctx)
  open_board(a)
  act(a,2,'board-edit')
  restored=board(a,'cold restart')
  assert restored['edit']['document']['text']=='Second private revision.'
  assert restored['collection']==sealed['collection'] and restored['copies']==second['copies']
  assert restored['writes']==[]
  act(a,2,'save-as')
  act(a,3,'save-documents')
  a.evaluate('settle()')
  exported=a.evaluate('detail()')
  assert exported['receipt']==expected and bytes(exported['data'])==text.encode()
  assert exported['board']==sealed['collection'] and not errors,errors
  shell(a,'nav-apps')
  shell(a,'provider-board_edit-revoke')
  assert board(a,'revocation persisted before closing')['access']['binding'] is None
 finally:
  ctx.close()
 ctx=context()
 try:
  a=page(ctx)
  open_board(a)
  denied_restart=board(a,'cold restart while revoked')
  assert not denied_restart.get('edit') and denied_restart['access']['binding'] is None
  assert denied_restart['copies']==second['copies'] and denied_restart['writes']==[] and not errors,errors
  print('PASS',backend,'same original, isolated edits, refusal, conflict, revoke, expiry and retry, source change, cold restart',flush=True)
 finally:
  ctx.close()

if __name__=='__main__':
 with sync_playwright() as pw:
  exercise(pw.chromium)
