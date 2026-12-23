#!/usr/bin/env python3
"""Normal CLI TestRun overlap, first-failure and retry integrity.

Runs only the normal Native Bridge API, without opening a browser or OS window.
Use a verified Bridge/CLI and an existing normal debug bundle; supply a fresh
output directory. The report records executable digests, never runtime tokens.
"""
import argparse,json,os,secrets,subprocess,tempfile,time,hashlib
from pathlib import Path
parser=argparse.ArgumentParser(description=__doc__)
for name in ('bridge','cli','bundle','web-root','out'):
 parser.add_argument('--'+name,type=Path,required=True)
parser.add_argument('--candidate',required=True)
a=parser.parse_args();out=a.out;out.mkdir(parents=True,exist_ok=False);bridge=a.bridge;cli=a.cli;
report={'passed':False,'candidate':a.candidate,'bundleFixtureSHA256':hashlib.sha256(a.bundle.read_bytes()).hexdigest(),'scope':'normal Native Bridge/CLI TestRun API only; no browser, GUI, or Linux OS-window claim','bridgeSHA256':hashlib.sha256(bridge.read_bytes()).hexdigest(),'cliSHA256':hashlib.sha256(cli.read_bytes()).hexdigest(),'checks':[]}
with tempfile.TemporaryDirectory(prefix='cavetto-l89-cli-') as td:
 td=Path(td);ready=td/'ready.json';env=os.environ.copy();env.update(CAVETTO_DEV_RUNTIME_TOKEN=secrets.token_hex(32),CAVETTO_DEV_OBSERVER_TOKEN=secrets.token_hex(32),XDG_STATE_HOME=str(td/'state'),CAVETTO_PREVIEW_WATCH='0');log=(out/'bridge.log').open('w');os.chmod(out/'bridge.log',0o600)
 process=subprocess.Popen([str(bridge),'--bundle',str(a.bundle),'--framework','solid','--web-root',str(a.web_root),'--data-dir',str(td/'data'),'--listen','127.0.0.1:0','--web-listen','127.0.0.1:0','--ready-file',str(ready)],env=env,stdout=log,stderr=subprocess.STDOUT)
 def call(args,error=False):
  r=subprocess.run([str(cli),'--ready-file',str(ready),'--principal','l89-normal-cli',*args],env=env,capture_output=True,text=True,timeout=30);reply=json.loads(r.stdout);assert reply.get('ok') is (not error),(args,reply);return reply
 try:
  deadline=time.monotonic()+20
  while not ready.exists():
   assert process.poll() is None,'Bridge exited';assert time.monotonic()<deadline,'ready timeout';time.sleep(.05)
  os.chmod(ready,0o600);call(['acquire','--role','controller','--ttl-secs','90']);started=call(['test','start','CV-2212-6B29','L89-first-failure'])['data'];run=started['run']['run_id'];first=started['attempt']['attempt_id'];stepA=call(['test','step-begin',run,'A',first])['data']['step']['step_id']
  for args in [['test','step-begin',run,'B',first],['test','attempt',run],['test','finish',run,'--status','passed']]:
   rejected=call(args,error=True);assert rejected['error']['code']=='TEST_RUN_ERROR';report['checks'].append({'rejected':args[1],'code':rejected['error']['code'],'message':rejected['error'].get('message')})
  call(['test','step-end',run,stepA,'--status','failed']);retry=call(['test','attempt',run])['data']['attempt'];assert retry['attempt_id']!=first and retry['attempt_index']==2;stepB=call(['test','step-begin',run,'B',retry['attempt_id']])['data']['step']['step_id'];call(['test','step-end',run,stepB,'--status','passed']);call(['test','finish',run,'--status','passed']);before=call(['test','inspect',run])['data'];late=call(['test','step-end',run,stepA,'--status','failed'],error=True);after=call(['test','inspect',run])['data'];assert before==after,'late failure changed persisted result';assert after['run']['status']=='passed';assert [a['status'] for a in after['attempts']]==['failed','passed'];assert {s['step_id']:s['status'] for s in after['steps']}=={stepA:'failed',stepB:'passed'};report.update(passed=True,detail=after,lateRejected=late['error']['code'])
 except Exception as error:report['failure']=str(error);raise
 finally:
  process.terminate()
  try:process.wait(timeout=10)
  except subprocess.TimeoutExpired:process.kill();process.wait()
  log.close();(out/'report.json').write_text(json.dumps(report,indent=2)+'\n')
print('PASS normal CLI L89 overlap rejection, two persisted attempts and late failure protection')
