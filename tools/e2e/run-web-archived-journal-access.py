#!/usr/bin/env python3
"""Test the archived Journal original separately from the J12 locked samples.

All installation, launch, note edits and permission changes use actual UI input.
Fault gates intervene only at browser I/O; raw policy/business records are read
for comparison. This is one signed identity, never two-app acceptance.
"""
import argparse,hashlib,json,runpy,tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser(description="Archived Journal original: signed install and same-identity formal-Web authorization diagnosis")
p.add_argument('--out',type=Path,required=True)
p.add_argument('--site',type=Path,required=True)
p.add_argument('--candidate',required=True)
root=Path(__file__).resolve().parents[2]
base=root/'docs/evidence/rune-linux-2026-12-20/ecosystem-signed/downloads'
p.add_argument('--first',type=Path,default=base/'Journal 1.cavetto')
p.add_argument('--public',type=Path,default=base/'publisher.pub')
a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
site=a.site;package=a.first;public=a.public
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
assert sha(package)=='0ce83794114e5fb3f9f4f3c8a2da0c19845337a1e54a0fde59acdb0ac3046c19'
assert sha(public)=='7c3c4592d8ff249e83516fa76af138505d216efcaabc2b05a924a39bc8b8c5cc'
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
report={'scope':'formal Web plus archived Journal original; same org.example.notes identity diagnostic only; not J12 locked package or two-identity acceptance','candidate':a.candidate,'package':sha(package),'publisher':sha(public),'steps':[],'errors':[],'phase':'startup'}
report['assets']={name:sha(site/name) for name in ['package-review.js','app-storage.js','cavetto-foundation.js','pkg/cavetto_rune_web_host_bg.wasm']}
report['faultInjection']='One-shot FileSystemFileHandle getFile/createWritable gates on selection.json; no direct policy or business writes'
with sync_playwright() as pw,tempfile.TemporaryDirectory(prefix='cavetto-old-journal-') as profile,product['serve'](site,[]) as origin:
 context=pw.chromium.launch_persistent_context(profile,executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1500})
 page=context.new_page();page.on('pageerror',lambda error:report['errors'].append(str(error)))
 for old in context.pages:
  if old!=page:old.close()
 def node(key,text='',after=0,frame=None,snap=None):
  handle=(frame or page).wait_for_function(product['LOOKUP'],arg={'snapshot':snap or snapshot,'id':key,'text':text,'after':after},timeout=20000)
  try:return handle.json_value()
  finally:handle.dispose()
 def click(key,frame=None,snap=None):
  before=node(key,frame=frame,snap=snap);b=before['bounds'];xy=[b['x']+b['width']/2,b['y']+b['height']/2]
  if frame:
   box=page.locator('#installed-app iframe').bounding_box();xy=[xy[0]+box['x'],xy[1]+box['y']]
  assert page.evaluate('([x,y])=>document.elementFromPoint(x,y)?.matches("canvas[data-rune-canvas],iframe")',xy),(key,xy)
  page.mouse.click(*xy);report['steps'].append({'canvasClick':key,'revision':before['revision'],'frame':before['frame']});return before
 try:
  page.goto(origin);page.wait_for_function('()=>startup.hidden||!retry.hidden',timeout=70000);assert page.locator('#startup').is_hidden(),page.locator('#status').inner_text()
  snapshot=page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
  click('nav-apps');node('apps-manage');click('apps-manage')
  report['phase']='package-review'
  for selector,path in [('#package-file',package),('#package-key',public)]:
   with page.expect_file_chooser() as chooser:page.locator(selector).click()
   chooser.value.set_files(path)
  page.locator('#package-approve').wait_for(timeout=30000)
  fields=page.locator('#package-review dd').all_text_contents();report['reviewFields']=fields
  assert fields[1:]==['org.example.notes','1',sha(public),sha(package),'storage.app'],fields
  page.screenshot(path=a.out/'original-consent.png')
  report['phase']='first-signed-frame'
  page.locator('#package-approve').click()
  page.locator('#package-review [role=status]').filter(has_text='Installed.').wait_for(timeout=35000)
  report['installed']=True;page.screenshot(path=a.out/'installed-original.png')
  page.locator('#package-close').click();node('apps-launch-0')
  report['phase']='launch-original';click('apps-launch-0')
  page.locator('#installed-app iframe').wait_for(timeout=35000)
  app=page.locator('#installed-app iframe').element_handle().content_frame();appSnapshot=app.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
  note=node('note-input',frame=app,snap=appSnapshot);report['noteControl']=note
  click('note-input',frame=app,snap=appSnapshot);page.keyboard.press('Control+A');page.keyboard.insert_text('Current candidate old Journal diagnostic')
  before=click('save-note',frame=app,snap=appSnapshot)
  savedFrame=app.wait_for_function("({snapshot,after})=>{const s=JSON.parse(snapshot(true));return s.sceneRevision>after&&JSON.stringify(s.gcp).includes('Saved locally')?{revision:s.sceneRevision,frame:s.frameSeq}:false}",arg={'snapshot':appSnapshot,'after':before['revision']},timeout=20000)
  report['savedFrame']=savedFrame.json_value();savedFrame.dispose()
  report['saved']=True;page.screenshot(path=a.out/'saved-old-journal.png')
  RECORD="""async()=>{let root=await navigator.storage.getDirectory();root=await root.getDirectoryHandle('cavetto-foundation');let dir=root;for(const name of ['system','packages','org.example.notes'])dir=await dir.getDirectoryHandle(name);const record=JSON.parse(await(await(await dir.getFileHandle('selection.json')).getFile()).text());let business=root;for(const name of ['sandboxes','org.example.notes','business',record.installation])business=await business.getDirectoryHandle(name);const data=JSON.parse(await(await(await business.getFileHandle(record.active.slot+'.json')).getFile()).text());return {record,data};}"""
  stored=page.evaluate(RECORD)
  assert stored['record']['active']['storage']=='granted'
  assert 'Current candidate old Journal diagnostic' in json.dumps(stored['data'])
  report['businessSaved']=True
  page.locator('#installed-close').click();page.locator('#installed-app').wait_for(state='hidden')
  click('nav-settings');node('settings-open-privacy');click('settings-open-privacy');node('settings-private-storage');click('settings-private-storage');node('access-storage-0')
  dialog=page.locator('#installed-app');permission=dialog.locator('#installed-permission');close=dialog.locator('#installed-close');status=dialog.locator('[role=status]')
  def access(expected,after=0):
   h=page.wait_for_function("""({snapshot,expected,after})=>{const s=JSON.parse(snapshot(true));if(s.sceneRevision<=after)return false;const names=[];const scan=n=>{if(n.bounds?.width>0&&n.bounds.height>0&&n.name)names.push(n.name);for(const c of n.children??[])scan(c);};scan(s.gcp.root);return names.includes(expected)?{revision:s.sceneRevision,frame:s.frameSeq,names}:false;}""",arg={'snapshot':snapshot,'expected':expected,'after':after},timeout=20000)
   try:return h.json_value()
   finally:h.dispose()
  def review(expected):
   before=node('access-storage-0');click('access-storage-0');permission.wait_for();assert permission.inner_text()==('Block private storage' if expected=='granted' else 'Allow private storage')
   return before
  def close_review():
   close.click();dialog.wait_for(state='hidden')
  def gate(kind):
   return page.evaluate_handle("""kind=>{const proto=FileSystemFileHandle.prototype;const name=kind==='read'?'getFile':'createWritable';const original=proto[name];const entered=Promise.withResolvers(),resume=Promise.withResolvers();proto[name]=async function(...args){if(this.name==='selection.json'){proto[name]=original;entered.resolve();if(await resume.promise)throw new DOMException('Explicit diagnostic '+kind+' failure','NotReadableError');}return original.apply(this,args);};return {entered:entered.promise,resume:resume.resolve};}""",kind)
  def entered(g):g.evaluate("g=>Promise.race([g.entered,new Promise((_,reject)=>setTimeout(()=>reject(Error('Fault gate not entered')),8000))])")
  def release(g):
   g.evaluate('g=>g.resume(true)');g.dispose()
  before=review('granted');close_review();allowed=access('Storage allowed',before['revision'])
  report['allowedBeforeFault']=dict(revision=allowed['revision'],frame=allowed['frame'])
  report['phase']='authorization-read-failure'
  g=gate('read');before=node('access-storage-0');click('access-storage-0');entered(g);release(g)
  status.filter(has_text='Could not verify access').wait_for();page.screenshot(path=a.out/'read-failure-dialog.png');close_review()
  unknown=access('Could not verify access. Close the app and try again.',before['revision'])
  assert 'Storage allowed' not in unknown['names']
  assert page.evaluate(RECORD)==stored
  report['readFailure']={'revision':unknown['revision'],'frame':unknown['frame'],'storedPolicy':'granted','staleAllowedAbsent':True}
  page.screenshot(path=a.out/'read-failure-new-frame.png')
  before=review('granted');close_review();access('Storage allowed',before['revision'])
  report['writeFaults']=[]
  def change(before_policy,fail):
   before=review(before_policy)
   permission.click();assert 'Confirm' in permission.inner_text()
   g=gate('write') if fail else None
   permission.click()
   if g:
    entered(g)
    assert close.is_disabled() and permission.is_hidden()
    assert ('Blocking' if before_policy=='granted' else 'Allowing')+' private storage' in status.inner_text()
    release(g)
    status.filter(has_text='Could not confirm the change').wait_for()
    close_review()
    observed=access('Could not verify access. Close the app and try again.',before['revision'])
    assert 'Storage allowed' not in observed['names'] and 'Access blocked' not in observed['names']
    current=page.evaluate(RECORD);assert current==stored
    report['writeFaults'].append({'attempt':'revoke' if before_policy=='granted' else 'restore','storedPolicy':before_policy,'revision':observed['revision'],'frame':observed['frame'],'staleStateAbsent':True})
    page.screenshot(path=a.out/('revoke-write-failure.png' if before_policy=='granted' else 'restore-write-failure.png'))
   else:
    dialog.wait_for(state='hidden')
    after_policy='denied' if before_policy=='granted' else 'granted'
    current=page.evaluate(RECORD)
    expected=json.loads(json.dumps(stored));expected['record']['active']['storage']=after_policy
    assert current==expected
    observed=access('Access blocked' if after_policy=='denied' else 'Storage allowed',before['revision'])
    report['steps'].append({'actualPolicyChange':after_policy,'revision':observed['revision'],'frame':observed['frame']})
    return current
  report['phase']='authorization-revoke-write-failure';change('granted',True)
  before=review('granted');close_review();access('Storage allowed',before['revision'])
  report['phase']='authorization-successful-revoke';stored=change('granted',False)
  report['phase']='authorization-restore-write-failure';change('denied',True)
  before=review('denied');close_review();access('Access blocked',before['revision'])
  report['phase']='authorization-successful-restore';stored=change('denied',False)
  assert stored['record']['active']['storage']=='granted'
  assert 'Current candidate old Journal diagnostic' in json.dumps(stored['data'])
  assert not report['errors'],report['errors']
  report['allFailurePoliciesUnchanged']=True
  report['phase']='old-original-current-candidate-authorization-diagnostic-complete';report['passed']=True

 except Exception as error:
  report['passed']=False;report['failure']=str(error);page.screenshot(path=a.out/'first-failure.png')
  report['dialogStatus']=page.locator('#package-review [role=status]').all_text_contents()+page.locator('#installed-app [role=status]').all_text_contents()
  raise
 finally:
  (a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');context.close()
print('PASS',a.candidate,'archived Journal same-identity authorization diagnosis')
