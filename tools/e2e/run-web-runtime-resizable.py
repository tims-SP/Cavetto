#!/usr/bin/env python3
"""Real formal-Web Rune canvas input for Settings' live RuntimeApps table and live Resizable panels.

Observe published GCP geometry and focus only; never inject app/controller actions.
Use a new --out directory so the first failed report and frame are preserved.
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import tempfile
from playwright.sync_api import sync_playwright

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--site',type=Path,required=True)
parser.add_argument('--out',type=Path,required=True)
parser.add_argument('--storage',choices=['OPFS','IndexedDB'],default='OPFS')
parser.add_argument('--candidate',required=True)
args=parser.parse_args()
args.out.mkdir(parents=True,exist_ok=False)
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
report={'scope':'formal Web packaged Rune canvas; RuntimeApps table, real pointer and keyboard only',
        'candidate':args.candidate,'storage':args.storage,'steps':[],'errors':[],'phase':'startup'}
report['assets']={name:hashlib.sha256((args.site/name).read_bytes()).hexdigest()
                  for name in ['apps/shell.js.json','apps/shell-deck.js.json','cavetto-foundation.js','pkg/cavetto_rune_web_host_bg.wasm']}
STATE="""({snapshot,expected,after,previous})=>{
 const s=JSON.parse(snapshot(true));if(s.sceneRevision<=after||!s.gcp?.root)return false;
 const all=[];const visit=n=>{if(n.bounds?.width>0&&n.bounds.height>0)all.push(n);for(const c of n.children??[])visit(c);};visit(s.gcp.root);
 const rows=all.filter(n=>n.id?.startsWith('settings-status-')).sort((a,b)=>a.bounds.y-b.bounds.y).map(n=>n.id.slice('settings-status-'.length));
 if(expected&&JSON.stringify(rows)!==JSON.stringify(expected))return false;
 const focus=all.find(n=>n.states?.focused)?.id;
 if(previous&&(s.frameSeq<=previous.frame||!focus||focus===previous.focus))return false;
 return {revision:s.sceneRevision,frame:s.frameSeq,rows,focus,
 page:all.find(n=>n.id==='settings-runtime-page')?.name,ids:all.map(n=>n.id)};
}"""
with sync_playwright() as pw, tempfile.TemporaryDirectory(prefix='cavetto-runtime-table-') as profile:
 with product['serve'](args.site,[]) as origin:
  context=pw.chromium.launch_persistent_context(profile,executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1500})
  if args.storage=='IndexedDB':context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined});")
  page=context.new_page()
  for old in context.pages:
   if old!=page:old.close()
  page.on('pageerror',lambda error:report['errors'].append(str(error)))
  held=False
  def node(key,text='',after=0):
   handle=page.wait_for_function(product['LOOKUP'],arg={'snapshot':snapshot,'id':key,'text':text,'after':after},timeout=20000)
   try:return handle.json_value()
   finally:handle.dispose()
  def state(expected=None,after=0,previous=None):
   handle=page.wait_for_function(STATE,arg={'snapshot':snapshot,'expected':expected,'after':after,'previous':previous},timeout=20000)
   try:return handle.json_value()
   finally:handle.dispose()
  def click(key,target,text=''):
   report['phase']=key
   before=node(key);box=before['bounds'];xy=[box['x']+box['width']/2,box['y']+box['height']/2]
   assert 0<=xy[0]<1400 and 0<=xy[1]<1500,(key,xy)
   assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy),(key,xy)
   page.mouse.click(*xy)
   observed=node(target,text,before['revision'])
   assert observed['frame']>before['frame']
   report['steps'].append({'pointer':key,'observed':target,'revision':observed['revision'],'frame':observed['frame']})
   return observed
  def focus(key):
   handle=page.wait_for_function("({snapshot,key})=>{const s=JSON.parse(snapshot(true));const todo=[s.gcp?.root];while(todo.length){const n=todo.pop();if(!n)continue;if(n.id===key&&n.states?.focused)return {id:n.id,frame:s.frameSeq};todo.push(...(n.children??[]));}return false;}",arg={'snapshot':snapshot,'key':key},timeout=15000)
   try:return handle.json_value()
   finally:handle.dispose()
  def sort_key(key,expected):
   report['phase']='keyboard-sort-'+key
   before=state();page.keyboard.press(key)
   after=state(expected,before['revision'])
   report['steps'].append({'keyboard':key,'observedRows':after['rows'],'revision':after['revision'],'frame':after['frame']})
  try:
   page.goto(origin)
   page.wait_for_function('()=>startup.hidden||!retry.hidden',timeout=70000)
   assert page.locator('#startup').is_hidden(),page.locator('#status').inner_text()
   assert len([worker for worker in page.workers if worker.url.endswith('/cavetto-spidermonkey-worker.js')])==8
   assert page.evaluate('()=>crossOriginIsolated')
   snapshot=page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
   report['browser']=context.browser.version
   click('nav-settings','settings-open-runtime')
   click('settings-open-runtime','settings-runtime-page','Page 1 of 1')
   ascending=['board','books','files','images','reader','video']
   initial=state(ascending)
   assert all('settings-run-'+app in initial['ids'] for app in ascending)
   report['phase']='enable-resizable'
   click('settings-runtime-split-toggle','settings-runtime-panels-sizes','Left 35%')
   def geometry():
    return page.evaluate("""snapshot=>{const s=JSON.parse(snapshot(true));const all=[];const visit=n=>{all.push(n);for(const c of n.children??[])visit(c);};visit(s.gcp.root);const get=id=>all.find(n=>n.id===id);return {revision:s.sceneRevision,frame:s.frameSeq,left:get('settings-runtime-panels-left')?.bounds,right:get('settings-runtime-panels-right')?.bounds,sizes:get('settings-runtime-panels-sizes')?.name,focus:all.find(n=>n.states?.focused)?.id,control:get('settings-runtime-panels-control')};}""",snapshot)
   def settled():
    page.evaluate('()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))')
   def measure(percent):
    node('settings-runtime-panels-sizes','Left '+str(percent)+'%');g=geometry();l=g['left'];r=g['right'];assert l['width']>0 and r['width']>0
    actual=100*l['width']/(l['width']+r['width']);assert abs(actual-percent)<1,(percent,actual,g)
    report['steps'].append({'measuredPercent':percent,'geometry':g});return g
   def drag(fraction,release=True):
    n=node('settings-runtime-panels-control');b=n['bounds'];page.mouse.move(b['x']+b['width']/2,b['y']+b['height']/2);page.mouse.down();page.mouse.move(b['x']+b['width']*fraction,b['y']+b['height']/2,steps=6);settled()
    if release:page.mouse.up()
   firstGeometry=measure(35)
   report['phase']='drag-preview-does-not-commit'
   drag(.8,False);preview=geometry();assert preview['sizes']==firstGeometry['sizes'] and preview['left']==firstGeometry['left']
   page.mouse.up();node('settings-runtime-panels-sizes','Left 70%');measure(70)
   report['phase']='Escape-cancels-drag'
   drag(.1,False);page.keyboard.press('Escape');page.mouse.up();settled();measure(70)
   report['phase']='keyboard-percent-and-bounds'
   focus('settings-runtime-panels-control');page.keyboard.press('ArrowLeft');measure(65)
   page.keyboard.press('Home');measure(20);page.keyboard.press('ArrowLeft');settled();measure(20)
   page.keyboard.press('End');measure(80);page.keyboard.press('ArrowRight');settled();measure(80)
   report['phase']='retire-captured-slider'
   drag(.3,False)
   # A modifier can advance the frame before Tab moves focus. Wait for both.
   cursor=state()
   for unused in range(35):
    if cursor['focus']=='settings-runtime-split-toggle':break
    page.keyboard.press('Shift+Tab')
    cursor=state(previous={'frame':cursor['frame'],'focus':cursor['focus']})
    report.setdefault('reverseTab',[]).append({'frame':cursor['frame'],'focus':cursor['focus']})
   else:raise AssertionError('Could not keyboard-focus layout toggle')
   page.keyboard.press('Enter');node('settings-runtime-split-toggle','Resize runtime panels');page.mouse.up();settled()
   assert geometry()['control'] is None
   click('settings-runtime-split-toggle','settings-runtime-panels-sizes','Left 80%');measure(80)
   click('settings-runtime-split-toggle','settings-runtime-split-toggle','Resize runtime panels')
   state(ascending)
   click('settings-runtime-page-size','settings-runtime-page','Page 1 of 2')
   first=state(ascending[:3]);assert all('settings-run-'+app not in first['ids'] for app in ascending[3:])
   click('settings-runtime-next','settings-runtime-page','Page 2 of 2')
   second=state(ascending[3:]);assert all('settings-run-'+app not in second['ids'] for app in ascending[:3])
   click('settings-runtime-previous','settings-runtime-page','Page 1 of 2');state(ascending[:3])
   click('settings-runtime-table-sort-name','settings-runtime-page','Page 1 of 2')
   descending=['video','reader','images']
   state(descending)
   click('settings-runtime-split-toggle','settings-runtime-panels-sizes','Left 80%');state(descending)
   click('settings-runtime-split-toggle','settings-runtime-split-toggle','Resize runtime panels');state(descending)
   click('settings-runtime-table-sort-name','settings-runtime-page','Page 1 of 2');state(ascending[:3])
   click('settings-runtime-table-sort-name','settings-runtime-page','Page 1 of 2');state(descending);focus('settings-runtime-table-sort-name')
   sort_key('Enter',ascending[:3]);focus('settings-runtime-table-sort-name')
   sort_key('Space',descending);focus('settings-runtime-table-sort-name')
   sort_key('Enter',ascending[:3])
   report['phase']='Tab-to-live-open'
   page.keyboard.press('Tab');focus('settings-run-board')
   report['steps'].append({'keyboard':'Tab','focused':'settings-run-board'})
   report['phase']='retired-pressed-open'
   page.keyboard.down('Space');held=True
   click('settings-runtime-next','settings-runtime-page','Page 2 of 2')
   retired=state(ascending[3:]);assert 'settings-run-board' not in retired['ids']
   page.keyboard.up('Space');held=False
   page.evaluate('()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))')
   after=state(ascending[3:]);assert after['page']=='Page 2 of 2'
   assert 'article-title' not in after['ids'] and 'board' not in after['ids']
   report['steps'].append({'keyboard':'Space held on retired Board Open, released after Next','page':after['page'],'rows':after['rows']})
   click('settings-runtime-previous','settings-runtime-page','Page 1 of 2')
   click('settings-runtime-table-sort-name','settings-runtime-page','Page 1 of 2');state(descending)
   sort_key('Enter',ascending[:3])
   page.keyboard.press('Tab');focus('settings-run-board')
   report['phase']='Enter-open-current-board'
   before=state();page.keyboard.press('Enter');opened=node('board','',before['revision'])
   report['steps'].append({'keyboard':'Enter','opened':'board','revision':opened['revision'],'frame':opened['frame']})
   assert not report['errors'],report['errors']
   page.screenshot(path=args.out/'opened-board.png')
   report['passed']=True
  except Exception as error:
   report['failure']=str(error)
   page.screenshot(path=args.out/'first-failure.png');report['passed']=False
   if 'snapshot' in locals():
    try:report['lastObserved']=state();(args.out/'failure-scene.json').write_text(page.evaluate('snapshot=>snapshot(true)',snapshot))
    except Exception as observation:report['observationError']=str(observation)
   raise
  finally:
   if held:
    try:
     # Retire the old Open control before releasing a held key during cleanup.
     click('nav-settings','settings-open-runtime')
    except Exception as cleanup:report['cleanupError']=str(cleanup)
    finally:
     try:page.keyboard.up('Space')
     except Exception as release:report['releaseError']=str(release)
   (args.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
   context.close()
print('PASS',args.storage,'formal RuntimeApps real canvas',len(report['steps']),'steps')
