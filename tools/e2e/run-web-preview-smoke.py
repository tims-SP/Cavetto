#!/usr/bin/env python3
"""Run a real standalone Preview smoke test with explicit versioned artifacts.

The web-root must contain default-feature Preview Rune bindings, the WASI worker,
normal debug JS releases and the local feed. Static-Web packaging is separate.
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import time
from playwright.sync_api import sync_playwright

parser=argparse.ArgumentParser(description=__doc__)
for key in ('bridge','web-root','out'):
 parser.add_argument('--'+key,type=Path,required=True)
parser.add_argument('--candidate',required=True)
parser.add_argument('--cli',type=Path)
a=parser.parse_args();a.out.mkdir(parents=True,exist_ok=False)
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
sha=lambda path:hashlib.sha256(path.read_bytes()).hexdigest()
report={'scope':'independent Web Preview default Rune WASM + WASI + native Bridge; actual browser canvas',
 'candidate':a.candidate,'steps':[],'errors':[],'phase':'startup','passed':False,'assets':{'bridge':sha(a.bridge)}}
for path in sorted(a.web_root.rglob('*')):
 if path.is_file() and ('pkg' in path.parts or path.name.endswith(('.debug.js','.debug.js.manifest.json','.xml'))):
  report['assets'][path.relative_to(a.web_root).as_posix()]=sha(path)
if a.cli:
 report['assets']['cli']=sha(a.cli)
 help_result=subprocess.run([a.cli,'--help'],capture_output=True,text=True,timeout=15)
 assert help_result.returncode==0 and 'Usage:' in help_result.stdout
 report['cliHelp']=True
with tempfile.TemporaryDirectory(prefix='cavetto-preview-smoke-') as temp:
 temp=Path(temp);ready=temp/'ready.json';log=(a.out/'bridge.log').open('w');(a.out/'bridge.log').chmod(0o600)
 command=[str(a.bridge),'--bundle','dist/shell.debug.js','--framework','foundation','--web-root',str(a.web_root),
  '--web-listen','127.0.0.1:0','--listen','127.0.0.1:0','--ready-file',str(ready),'--data-dir',str(temp/'data')]
 process=subprocess.Popen(command,cwd=a.web_root,stdout=log,stderr=subprocess.STDOUT)
 try:
  deadline=time.monotonic()+40
  while not ready.exists():
   assert process.poll() is None,'Bridge exited; inspect private bridge.log'
   if time.monotonic()>deadline:raise TimeoutError('Bridge did not create ready file')
   time.sleep(.05)
  ready.chmod(0o600);connection=json.loads(ready.read_text())
  assert connection['preview_url'].startswith('http://127.0.0.1:')
  with sync_playwright() as pw:
   context=pw.chromium.launch_persistent_context(str(temp/'browser'),executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1500})
   page=context.new_page();page.on('pageerror',lambda error:report['errors'].append(str(error)))
   for old in context.pages:
    if old!=page:old.close()
   def node(key,text='',after=0):
    h=page.wait_for_function(product['LOOKUP'],arg={'snapshot':snapshot,'id':key,'text':text,'after':after},timeout=20000)
    try:return h.json_value()
    finally:h.dispose()
   def click(key,target,text='',file=None):
    report['phase']=key;before=node(key);b=before['bounds'];canvas=page.locator('canvas[data-rune-canvas]').bounding_box()
    xy=[canvas['x']+b['x']+b['width']/2,canvas['y']+b['y']+b['height']/2]
    assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy)
    if file:
     with page.expect_file_chooser() as chooser:page.mouse.click(*xy)
     chooser.value.set_files(file)
    else:page.mouse.click(*xy)
    observed=node(target,text,before['revision']);assert observed['frame']>before['frame']
    report['steps'].append({'input':key,'observed':target,'revision':observed['revision'],'frame':observed['frame']})
   try:
    page.goto(connection['preview_url'])
    page.locator('#cavetto-startup').wait_for(state='hidden',timeout=70000)
    assert page.locator('#cavetto-preview-hud').is_visible()
    assert page.evaluate('()=>crossOriginIsolated')
    snapshot=page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
    node('nav-reader');assert len([w for w in page.workers if w.url.endswith('/platforms/web/cavetto-spidermonkey-worker.js')])==8
    click('nav-reader','article-title','Save a story')
    click('reader-source-menu','reader-open-opml')
    xml=b'<opml version="2.0"><body><outline text="Preview feed" xmlUrl="https://example.com/feed.xml"/></body></opml>'
    click('reader-open-opml','reader-opml-preview','1 new',file={'name':'preview.opml','mimeType':'text/xml','buffer':xml})
    click('reader-cancel-opml','reader-opml-status','Import cancelled')
    click('nav-settings','settings-open-runtime')
    click('settings-open-runtime','settings-runtime-page','Page 1 of 1')
    report['browserReports']=page.evaluate("async()=>{const s=await(await fetch('/bridge/state')).json();return s.browserReports;}")
    assert report['browserReports']['workerBooted'] and report['browserReports']['backend']=='rune'
    announcement=next(json.loads(line.split(':',1)[1]) for line in (a.out/'bridge.log').read_text().splitlines() if line.startswith('CAVETTO_WEB_BRIDGE_READY:'))
    assert announcement['engine']=='spidermonkey-worker' and announcement['coop_coep'] is True
    report['announcedEngine']=announcement['engine']
    page.screenshot(path=a.out/'actual-preview.png');assert not report['errors'],report['errors'];report['passed']=True
   except Exception as error:
    report['passed']=False;report['failure']=str(error);page.screenshot(path=a.out/'first-failure.png');raise
   finally:context.close()
 except Exception as error:
  report['failure']=str(error)
  raise
 finally:
  if process.poll() is None:
   process.terminate()
   try:process.wait(timeout=10)
   except subprocess.TimeoutExpired:process.kill();process.wait(timeout=5)
  log.close();(a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
print('PASS standalone Preview smoke',a.candidate)
