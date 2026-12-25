#!/usr/bin/env python3
"""Actual CLI recording, real Canvas input and isolated replay of an SDK project.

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
report={'passed':False,'candidate':a.candidate,'scope':'standalone Preview CLI host.input actual Canvas + native isolated replay VM; physical-user auto-recording unverified','queries':{},'phase':'startup','assets':{'bridge':sha(a.bridge),'cli':sha(a.cli)}}
for p in sorted(project.rglob('*')):
 if p.is_file() and 'node_modules' not in p.parts:report['assets']['project/'+p.relative_to(project).as_posix()]=sha(p)
report['inputIdentity']=json.loads((web/'source-inputs.json').read_text())

with tempfile.TemporaryDirectory(prefix='source-preview-') as td:
 td=Path(td);ready=td/'ready.json'; env=os.environ.copy();ct=secrets.token_hex(32);ob=secrets.token_hex(32);env.update(CAVETTO_DEV_RUNTIME_TOKEN=ct,CAVETTO_DEV_OBSERVER_TOKEN=ob,CAVETTO_PREVIEW_WATCH='0',XDG_STATE_HOME=str(td/'state'));log=(out/'bridge.log').open('w');os.chmod(out/'bridge.log',0o600)
 p=subprocess.Popen([str(a.bridge),'--project',str(project),'--web-root',str(web),'--web-listen','127.0.0.1:0','--listen','127.0.0.1:0','--ready-file',str(ready)],cwd=project,env=env,stdout=log,stderr=subprocess.STDOUT)
 def cli(args,observer=False,denied=False,expected_error=None):
  e=env.copy();e['CAVETTO_DEV_RUNTIME_TOKEN']=ob if observer else ct
  r=subprocess.run([str(a.cli),'--ready-file',str(ready),'--principal','source-observer' if observer else 'source-controller',*args],cwd=project,env=e,capture_output=True,text=True,timeout=60)
  data=json.loads(r.stdout);assert data['ok'] is (not denied and expected_error is None),data
  if denied:assert data['error']['code']=='PERMISSION_DENIED'
  if expected_error:assert data['error']['code']==expected_error,data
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
    node('one-source','First 0');node('two-source','Second 0')
    cli(['acquire','--role','controller','--ttl-secs','120'])
    report['phase']='record-start-source-capture'
    source_path=project/'dist/app.debug.js';source_sha=sha(source_path)
    backup=source_path.with_name('app.debug.js.recording-test-original');assert not backup.exists()
    source_path.rename(backup)
    try:started=cli(['record','start','org.example.source-boundary'])['data']['recording']
    finally:backup.rename(source_path)
    assert sha(source_path)==source_sha
    assert started['artifact_digest']==source_sha
    report['activatedMemorySource']={'sourcePathTemporarilyMissing':True,'restoredOriginalSHA256':source_sha,'recordingDigestMatches':True}
    rid=started['recording_id']
    report['recordingId']=rid;report['bundleArtifactPresent']=bool(started.get('bundle_artifact_id'))
    assert report['bundleArtifactPresent']
    report['phase']='one-real-canvas-cli-host-input'
    before=node('one-source','First 0');report['hostInputReceipt']=cli(['act','one-source'])['data'];live=node('one-source','First 1',before['revision']);node('two-source','Second 0')
    cli(['record','stop']);journal=cli(['record','inspect',rid]);entries=journal['data']['entries']
    assert len(entries)==1 and entries[0]['family']=='host_input' and entries[0]['replay_policy']=='deterministic'
    events=entries[0]['payload']['events'];assert events and all(isinstance(event.get('event_type'),str) for event in events)
    report['privateEventCount']=len(events)
    private=out/'private-record-inspect.json';private.write_text(json.dumps(journal));os.chmod(private,0o600)
    trace=out/'readonly.cavtrace'
    exported=subprocess.run(['python3',str(root/'tools/export_trace.py'),str(private),'--out',str(trace)],capture_output=True,text=True,timeout=30)
    assert exported.returncode==0,exported.stderr
    raw=trace.read_bytes();assert raw.startswith(b'CAVTRACE1\n')
    import struct
    size=struct.unpack('<I',raw[10:14])[0];index=json.loads(raw[46:46+size])
    def private_keys(value):
     if isinstance(value,dict):
      assert not {'events','payload','manifest','bundle','bundleBase64','bundle_artifact_id','recorded_sdk_manifest'} & value.keys()
      for child in value.values():private_keys(child)
     elif isinstance(value,list):
      for child in value:private_keys(child)
    private_keys(index);assert (project/'dist/app.debug.js').read_bytes() not in raw
    report['readonlyExport']={'sha256':sha(trace),'privateSourceAndEventsAbsent':True,'entries':len(index['entries'])}
    report['actualSceneObservations']=[]
    def inspect(replay):
     observation=cli(['replay','inspect',replay,'scene'])['data']
     report['actualSceneObservations'].append({'replayId':replay,'cursor':observation['replay']['current_seq'],
      'vm':observation['target_cursor']['vm'],'lastSeq':observation['target_cursor']['last_seq'],
      'sceneProjection':observation['target_cursor']['sceneProjection']})
     return observation
    def label(observation,public):
     projection=observation['target_cursor']['sceneProjection'];assert projection['truncated'] is False
     nodes={n['id']:n for n in projection['nodes']};found=[n for n in nodes.values() if n['publicId']==public];assert len(found)==1,(public,found)
     def text(n):return ' '.join([n['data'],*(text(nodes[c]) for c in n['children'])])
     return text(found[0])
    def open_replay(recording):
     opened=cli(['replay','open',recording])['data']['replay'];rep=opened['replay_id'];initial=inspect(rep)
     assert initial['replay']['current_seq']==0 and 'First 0' in label(initial,'one-source') and 'Second 0' in label(initial,'two-source')
     assert initial['target_cursor']['vm']=='spidermonkey-fresh-vm';return rep
    report['phase']='fresh-isolated-vm-step-once'
    first=open_replay(rid);second=open_replay(rid);assert first!=second
    cli(['replay','step',first]);after=inspect(first);assert after['replay']['current_seq']==1 and 'First 1' in label(after,'one-source') and 'Second 0' in label(after,'two-source')
    assert 'First 0' in label(inspect(second),'one-source')
    cli(['replay','step',first]);assert 'First 1' in label(inspect(first),'one-source')
    node('one-source','First 1');node('two-source','Second 0')
    report['executed']={'freshVMFirst':'First 0 → First 1','independentSecondVM':'First 0','live':'First 1','secondButton':'Second 0','cursor':1,'replayStatus':after['replay']['status']}
    cli(['replay','close',first]);cli(['replay','close',second])
    report['phase']='reject-summary-and-malformed-tail-without-advancing'
    report['negativeBoundaries']=[]
    cases=[('summary','host_input',{'action':'click','targetId':'one-source'}),
      ('malformed-tail','host_input',{'events':[events[0],{}]}),
      ('empty-events','host_input',{'events':[]}),
      ('unsupported-storage','storage',{'response':{'saved':True}}),
      ('checkpoint','state_checkpoint',{'note':'no application side effect'})]
    for name,family,payload in cases:
     rec=cli(['record','start','org.example.source-boundary'])['data']['recording']['recording_id']
     entry=out/('private-'+name+'.json');entry.write_text(json.dumps({'family':family,'replayPolicy':'deterministic','payload':payload}));os.chmod(entry,0o600)
     cli(['record','ingest','--file',str(entry)]);cli(['record','stop']);rep=open_replay(rec)
     result=cli(['replay','step',rep],expected_error=None if name=='checkpoint' else 'REPLAY_ERROR')
     observation=inspect(rep);assert observation['replay']['current_seq']==(1 if name=='checkpoint' else 0)
     assert 'First 0' in label(observation,'one-source') and 'Second 0' in label(observation,'two-source')
     if name!='checkpoint':
      expected='UNSUPPORTED_REPLAY_BOUNDARY' if name=='unsupported-storage' else 'INVALID_REPLAY_INPUT'
      assert expected in result['error']['message'],result
     report['negativeBoundaries'].append({'name':name,'cursor':observation['replay']['current_seq'],'button':'First 0','error':result.get('error',{}).get('code')})
     cli(['replay','close',rep])
    node('one-source','First 1');node('two-source','Second 0');page.screenshot(path=out/'actual-recording-live.png');report['passed']=True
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
