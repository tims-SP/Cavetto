#!/usr/bin/env python3
"""Actual standalone Preview SourceLookup boundaries, ownership and Controller checks.

Project must be a normal SDK debug build of tests/fixtures/source-lookup.
No token is published; the app declares no capabilities.
"""
import argparse,hashlib,json,os,secrets,subprocess,tempfile,time,runpy
from pathlib import Path
from playwright.sync_api import sync_playwright
parser=argparse.ArgumentParser(description=__doc__)
for key in ('bridge','cli','web-root','project','out'):
 parser.add_argument('--'+key,type=Path,required=True)
parser.add_argument('--candidate',required=True)
a=parser.parse_args(); root=Path(__file__).resolve().parents[2];web=a.web_root;project=a.project;out=a.out;out.mkdir(parents=True,exist_ok=False)
lookup=runpy.run_path(str(root/'tools/e2e/run-web-product.py'))['LOOKUP']
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
manifest=json.loads((project/'dist/app.debug.js.manifest.json').read_text());assert manifest['capabilities']==[]
report={'passed':False,'candidate':a.candidate,'scope':'standalone Preview normal Bridge/CLI actual SDK project','queries':{},'phase':'startup','assets':{'bridge':sha(a.bridge),'cli':sha(a.cli)}}
for p in sorted(project.rglob('*')):
 if p.is_file() and 'node_modules' not in p.parts:report['assets']['project/'+p.relative_to(project).as_posix()]=sha(p)
report['inputIdentity']=json.loads((web/'source-inputs.json').read_text())

with tempfile.TemporaryDirectory(prefix='source-preview-') as td:
 td=Path(td);ready=td/'ready.json'; env=os.environ.copy();ct=secrets.token_hex(32);ob=secrets.token_hex(32);env.update(CAVETTO_DEV_RUNTIME_TOKEN=ct,CAVETTO_DEV_OBSERVER_TOKEN=ob,CAVETTO_PREVIEW_WATCH='0',XDG_STATE_HOME=str(td/'state'));log=(out/'bridge.log').open('w');os.chmod(out/'bridge.log',0o600)
 p=subprocess.Popen([str(a.bridge),'--project',str(project),'--web-root',str(web),'--web-listen','127.0.0.1:0','--listen','127.0.0.1:0','--ready-file',str(ready)],cwd=project,env=env,stdout=log,stderr=subprocess.STDOUT)
 def cli(args,observer=False,denied=False):
  e=env.copy();e['CAVETTO_DEV_RUNTIME_TOKEN']=ob if observer else ct
  r=subprocess.run([str(a.cli),'--ready-file',str(ready),'--principal','source-observer' if observer else 'source-controller',*args],cwd=project,env=e,capture_output=True,text=True,timeout=60)
  data=json.loads(r.stdout);assert data['ok'] is (not denied),data
  if denied:assert data['error']['code']=='PERMISSION_DENIED'
  return data
 try:
  end=time.monotonic()+45
  while not ready.exists():
   assert p.poll() is None,'Bridge exited'
   assert time.monotonic()<end,'no ready';time.sleep(.05)
  os.chmod(ready,0o600);connection=json.loads(ready.read_text())
  with sync_playwright() as pw:
   ctx=pw.chromium.launch_persistent_context(str(td/'browser'),executable_path='/usr/bin/chromium',viewport={'width':1200,'height':1000});page=ctx.new_page()
   for old in ctx.pages:
    if old!=page:old.close()
   try:
    page.goto(connection['preview_url']);page.locator('#cavetto-startup').wait_for(state='hidden',timeout=70000)
    snap=page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
    def node(id,text='',after=0):
     h=page.wait_for_function(lookup,arg={'snapshot':snap,'id':id,'text':text,'after':after},timeout=20000)
     try:return h.json_value()
     finally:h.dispose()
    def click(id):
     n=node(id);b=n['bounds'];c=page.locator('canvas[data-rune-canvas]').bounding_box();xy=[c['x']+b['x']+b['width']/2,c['y']+b['y']+b['height']/2];assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy);page.mouse.click(*xy);return n
    node('one-source','First 0');node('two-source','Second 0');report['phase']='queries'
    for q in ['src/one/main.tsx','src/two/main.tsx','src/main.tsx','one/main.tsx','main.tsx','ne/main.tsx','wo/main.tsx','ain.tsx','']:
     data=cli(['source','--file',q],observer=True)['data'];report['queries'][q]=data
     if q in ['ne/main.tsx','wo/main.tsx','ain.tsx','']:assert not data['instances'] and not data['sceneNodes'],q
     else:assert data['instances'] and data['sceneNodes'],q
    ids=lambda d:{x['instance_id'] for x in d['instances']}
    full=set().union(*(ids(report['queries'][q]) for q in ['src/one/main.tsx','src/two/main.tsx','src/main.tsx']))
    assert ids(report['queries']['main.tsx'])==full
    direct=cli(['source','--id','one-source'],observer=True)['data'];report['direct']=direct
    assert direct['status']=='resolved' and direct['stale'] is False
    assert direct['activeCodeRevision']==direct['sourcemapRevision']==manifest['code_revision']
    assert direct['matches'][0]['projectSource']=={'line':5,'ownerIndex':0,'path':'src/one/main.tsx'}
    line=cli(['source','--file','src/one/main.tsx','--line','5'],observer=True)['data'];assert line['instances'] and line['sceneNodes'];report['line5']=line
    wrong=cli(['source','--file','src/one/main.tsx','--line','999'],observer=True)['data'];assert not wrong['instances'] and not wrong['sceneNodes'];report['line999']=wrong
    report['observerAct']=cli(['act','one-source'],observer=True,denied=True);node('one-source','First 0')
    report['observerLoad']=cli(['source','--load-map',str(project/'dist/app.debug.js.map')],observer=True,denied=True)
    report['lease']=cli(['acquire','--role','controller','--ttl-secs','30']);report['controllerAct']=cli(['act','one-source']);node('one-source','First 1')
    report['phase']='retirement';before=node('one-source');click('toggle-first');page.wait_for_timeout(250)
    retired=cli(['source','--file','src/one/main.tsx'],observer=True)['data'];report['retired']=retired;assert not retired['sceneNodes']
    click('toggle-first');after=node('one-source','First 0',before['revision']);report['remounted']=cli(['source','--id','one-source'],observer=True)['data'];assert after['revision']>before['revision']
    fresh=report['remounted'];assert fresh['matches'][0]['nodeId']!=direct['matches'][0]['nodeId']
    assert fresh['matches'][0]['components'][0]['instance_id']!=direct['matches'][0]['components'][0]['instance_id']
    assert fresh['activeCodeRevision']==fresh['sourcemapRevision']==manifest['code_revision'] and fresh['stale'] is False
    assert page.locator('#cavetto-preview-hud').is_visible() and page.evaluate('()=>crossOriginIsolated');page.screenshot(path=out/'actual-source-preview.png');report['passed']=True
   except Exception:
    page.screenshot(path=out/'first-failure.png');raise
   finally:ctx.close()
 except Exception as e:report['failure']=str(e);raise
 finally:
  p.terminate()
  try:p.wait(timeout=10)
  except subprocess.TimeoutExpired:p.kill();p.wait()
  log.close();(out/'report.json').write_text(json.dumps(report,indent=2)+'\n')
print('PASS',out)
