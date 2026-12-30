#!/usr/bin/env python3
"""Actual physical pointer/keyboard and CLI mixed recording with isolated replay.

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
report={'passed':False,'candidate':a.candidate,'scope':'standalone SDK Preview actual trusted pointer/keyboard, mixed CLI input, private managed recording and isolated native replay','queries':{},'phase':'startup','assets':{'bridge':sha(a.bridge),'cli':sha(a.cli)}}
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
   ctx=pw.chromium.launch_persistent_context(str(td/'browser'),executable_path='/usr/bin/chromium',viewport={'width':1200,'height':1000},has_touch=True);page=ctx.new_page()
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
    node('one-source','First 0');node('two-source','Second 0');node('private-note-value','Empty note')
    assert len([worker for worker in page.workers if worker.url.endswith('/platforms/web/cavetto-spidermonkey-worker.js')])==1
    telemetry=[]
    def observe_request(request):
     if request.url.endswith('/bridge/telemetry') and request.post_data:
      body=json.loads(request.post_data)
      assert 'recordingEvents' not in body and 'capturedEvents' not in body
      for event in body.get('hostEvents',[]):
       assert not {'text','key','value','events','capturedEvents'} & event.keys()
       telemetry.append(event)
    page.on('request',observe_request)
    def boot():
     page.locator('#cavetto-startup').wait_for(state='hidden',timeout=70000)
     return page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
    # Ordinary pre-recording interaction is followed by a real reload to make
    # the captured source's initial application state reproducible in a new VM.
    report['phase']='outside-explicit-capture';click('one-source');node('one-source','First 1')
    page.reload();snap=boot();node('one-source','First 0')
    cli(['acquire','--role','controller','--ttl-secs','120'])
    report['phase']='start-physical-capture'
    started=cli(['record','start','org.example.physical-recording'])['data']['recording'];rid=started['recording_id']
    report['recordingId']=rid;assert started['bundle_artifact_id']
    report['phase']='physical-pointer-and-keyboard'
    before=node('one-source');click('one-source');node('one-source','First 1',before['revision'])
    page.keyboard.press('Space');node('one-source','First 2')
    report['phase']='interleaved-cli-and-physical-keyboard'
    cli(['act','two-source']);node('two-source','Second 1')
    # A conflicting locator must neither activate the focused button nor
    # move focus. The next physical Enter still belongs to the second button.
    refused=cli(['act','one-source','--action','key_down','--value','Enter'],expected_error='HOST_ACTION_FAILED')
    assert 'NODE_NOT_ACTIONABLE' in refused['error']['message'],refused['error']
    node('one-source','First 2');node('two-source','Second 1')
    report['conflictingKeyRejected']=True
    page.keyboard.press('Enter');node('two-source','Second 2')
    click('private-note');secret='private-keyboard-42';page.keyboard.type(secret,delay=12);node('private-note-value',secret)
    report['phase']='trusted-pointer-cancel'
    b=node('one-source')['bounds'];canvas=page.locator('canvas[data-rune-canvas]').bounding_box();x=canvas['x']+b['x']+b['width']/2;y=canvas['y']+b['y']+b['height']/2
    cdp=ctx.new_cdp_session(page)
    try:
     cdp.send('Input.dispatchTouchEvent',{'type':'touchStart','touchPoints':[{'x':x,'y':y,'id':1,'force':1}]})
    finally:cdp.send('Input.dispatchTouchEvent',{'type':'touchCancel','touchPoints':[]})
    page.wait_for_timeout(150);node('one-source','First 2');node('two-source','Second 2')
    report['pointerCancel']='trusted Chromium touchStart/touchCancel; no extra activation'
    entry=out/'private-blocked-ingest.json';entry.write_text(json.dumps({'family':'state_checkpoint','payload':{}}));os.chmod(entry,0o600)
    blocked=cli(['record','ingest','--file',str(entry)],expected_error='UNSUPPORTED_RECORDING_BOUNDARY')
    report['manualIngestRejected']=blocked['error']['code']
    report['phase']='capture-without-committed-cursor'
    capture=cli(['capture','--mode','window','--out',str(out/'private-unlinked-canvas.png')])
    assert capture['data']['recordingStep'] is None
    report['captureRecordingStep']=None
    report['phase']='stop-fence'
    stopped=cli(['record','stop'])['data']['recording'];assert stopped['completeness']=='complete'
    journal=cli(['record','inspect',rid]);entries=journal['data']['entries'];assert entries
    assert all(entry['family']=='host_input' and entry['replay_policy']=='deterministic' for entry in entries)
    actors=[entry['origin_actor'] for entry in entries];assert actors[0]=='user' and actors[-1]=='user' and actors.count('agent')==1
    events=[event for entry in entries for event in entry['payload']['events']]
    activation=lambda public:sum(event.get('event_type')=='click' and event.get('phase')=='target' and event.get('public_id')==public for event in events)
    assert activation('one-source')==2 and activation('two-source')==2
    assert secret in json.dumps(events)
    private=out/'private-record-inspect.json';private.write_text(json.dumps(journal));os.chmod(private,0o600)
    trace=out/'readonly.cavtrace';exported=subprocess.run(['python3',str(root/'tools/export_trace.py'),str(private),'--out',str(trace)],capture_output=True,text=True,timeout=30);assert exported.returncode==0,exported.stderr
    raw=trace.read_bytes();assert secret.encode() not in raw and (project/'dist/app.debug.js').read_bytes() not in raw
    import struct
    index=json.loads(raw[46:46+struct.unpack('<I',raw[10:14])[0]])
    def check_public(value):
     if isinstance(value,dict):
      assert not {'events','payload','manifest','bundle','bundleBase64','bundle_artifact_id','recorded_sdk_manifest'} & value.keys()
      for child in value.values():check_public(child)
     elif isinstance(value,list):
      for child in value:check_public(child)
    check_public(index)
    report['readonlyExport']={'sha256':sha(trace),'privateTextEventsAndSourceAbsent':True}
    report['orderedActors']=actors;report['eventCount']=len(events);report['activationCounts']={'one-source':activation('one-source'),'two-source':activation('two-source')}
    # A post-stop real click must change the live app, not the closed recording.
    click('one-source');node('one-source','First 3');assert len(cli(['record','inspect',rid])['data']['entries'])==len(entries)
    report['actualSceneObservations']=[]
    def inspect(replay):
     observation=cli(['replay','inspect',replay,'scene'])['data']
     report['actualSceneObservations'].append({'replayId':replay,'cursor':observation['replay']['current_seq'],'sceneProjection':observation['target_cursor']['sceneProjection']})
     return observation
    def label(observation,public):
     projection=observation['target_cursor']['sceneProjection'];assert projection['truncated'] is False
     nodes={n['id']:n for n in projection['nodes']};found=[n for n in nodes.values() if n['publicId']==public];assert len(found)==1
     def text(n):return ' '.join([n['data'],*(text(nodes[c]) for c in n['children'])])
     return text(found[0])
    def open_replay(recording):
     replay=cli(['replay','open',recording])['data']['replay']['replay_id'];initial=inspect(replay)
     assert initial['replay']['current_seq']==0 and 'First 0' in label(initial,'one-source') and 'Second 0' in label(initial,'two-source') and 'Empty note' in label(initial,'private-note-value')
     return replay
    report['phase']='actual-isolated-replay-of-physical-and-cli-input'
    first=open_replay(rid);second=open_replay(rid)
    for unused in entries:cli(['replay','step',first])
    after=inspect(first);assert after['replay']['current_seq']==len(entries)
    assert 'First 2' in label(after,'one-source') and 'Second 2' in label(after,'two-source') and secret in label(after,'private-note-value')
    assert 'First 0' in label(inspect(second),'one-source')
    node('one-source','First 3');node('two-source','Second 2');node('private-note-value',secret)
    report['executed']={'replayFirst':'First 2','replaySecond':'Second 2','privateTextRestored':True,'independentVM':'First 0','live':'First 3','cursor':len(entries),'status':after['replay']['status']}
    cli(['replay','close',first]);cli(['replay','close',second])
    report['phase']='transport-failure-closes-capture-and-persists-incomplete'
    page.reload();snap=boot();node('one-source','First 0')
    failed_id=cli(['record','start','org.example.physical-recording'])['data']['recording']['recording_id']
    page.route('**/bridge/poll',lambda route:route.abort('failed'))
    page.locator('#cavetto-host-error-banner').filter(has_text='lost its host').wait_for(state='visible',timeout=12000)
    page.unroute('**/bridge/poll');click('one-source');node('one-source','First 1')
    failed=cli(['record','stop'],expected_error='RECORDING_CAPTURE_FAILED')
    broken=cli(['record','inspect',failed_id])['data'];assert broken['recording']['completeness']=='incomplete'
    report['failureBoundary']={'code':failed['error']['code'],'completeness':broken['recording']['completeness'],'entries':len(broken['entries'])}
    report['phase']='start-timeout-revokes-pending-epoch'
    page.reload();snap=boot();node('one-source','First 0')
    known={record['recording_id'] for record in cli(['record','list'])['data']['recordings']}
    page.route('**/bridge/poll',lambda route:route.abort('failed'))
    delayed=subprocess.Popen([str(a.cli),'--ready-file',str(ready),'--principal','source-controller','record','start','org.example.physical-recording'],cwd=project,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    began=time.monotonic()
    try:
     deadline=time.monotonic()+20
     while delayed.poll() is None:
      assert time.monotonic()<deadline,'start timeout did not finish'
      page.wait_for_timeout(50)
     output,errors=delayed.communicate(timeout=5);timed_out=json.loads(output)
     assert timed_out['ok'] is False and timed_out['error']['code']=='RECORDING_CAPTURE_FAILED',timed_out
     assert time.monotonic()-began>=7,'failure was not the actual native browser fence timeout'
    finally:
     page.unroute('**/bridge/poll')
     if delayed.poll() is None:delayed.terminate();delayed.wait(timeout=5)
    failed_start=[record for record in cli(['record','list'])['data']['recordings'] if record['recording_id'] not in known]
    assert len(failed_start)==1 and failed_start[0]['completeness']=='incomplete'
    click('one-source');node('one-source','First 1')
    timed_journal=cli(['record','inspect',failed_start[0]['recording_id']])['data'];assert not timed_journal['entries']
    report['startTimeout']={'code':timed_out['error']['code'],'completeness':'incomplete','noLateCaptureEntries':True}
    report['phase']='fresh-recording-after-failed-fence'
    page.reload();snap=boot();node('one-source','First 0')
    recovered=cli(['record','start','org.example.physical-recording'])['data']['recording']['recording_id']
    click('one-source');node('one-source','First 1');assert cli(['record','stop'])['data']['recording']['completeness']=='complete'
    replay=open_replay(recovered);recovered_entries=cli(['record','inspect',recovered])['data']['entries']
    for unused in recovered_entries:cli(['replay','step',replay])
    assert 'First 1' in label(inspect(replay),'one-source');cli(['replay','close',replay])
    report['recovered']=True
    report['phase']='noninitial-state-must-not-complete-as-if-restored'
    page.reload();snap=boot();node('one-source','First 0')
    for count in range(1,6):click('one-source');node('one-source','First '+str(count))
    late=cli(['record','start','org.example.physical-recording'])['data']['recording']['recording_id']
    click('one-source');node('one-source','First 6');cli(['record','stop'])
    late_entries=cli(['record','inspect',late])['data']['entries'];assert late_entries
    assert all(isinstance(entry.get('expected_scene_rev'),int) and entry['expected_scene_rev']>0 for entry in late_entries)
    isolated=open_replay(late)
    for unused in late_entries:cli(['replay','step',isolated])
    diverged=inspect(isolated);assert diverged['replay']['status']=='diverged'
    mismatch=diverged['replay']['first_divergence'];assert mismatch['kind']=='scene_revision_mismatch'
    assert 'First 1' in label(diverged,'one-source');node('one-source','First 6')
    report['noninitialState']={'live':'First 6','freshVM':'First 1','status':'diverged','mismatch':mismatch,
      'expectedAfterRevisions':[entry['expected_scene_rev'] for entry in late_entries]}
    cli(['replay','close',isolated]);report['redactedHostEvents']=telemetry
    page.screenshot(path=out/'actual-physical-recording.png');report['passed']=True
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
