import json,subprocess,sys
exe = [d['executable'] for d in map(json.loads,subprocess.check_output(['cargo','test','--locked','-p','cavetto-runtime','--lib','--no-run','--message-format=json-render-diagnostics']).splitlines()) if d.get('executable') and d['target']['name']=='cavetto_runtime']
assert len(exe)==1
result=subprocess.run([exe[0],'--ignored','--exact','controlled_dependency::tests::controlled_storage_ipc_fixture','--nocapture'],input='status\nconsume\nstatus\nconsume\nstatus\nquit\n',capture_output=True,text=True,timeout=20,check=True)
messages=[json.loads(l.split('L87IPC ',1)[1]) for l in result.stdout.splitlines() if 'L87IPC ' in l]
assert len(messages)==6, result.stdout[-600:]
assert messages[0]=={'ready':True} and messages[1]=={'calls':0,'remaining':1} and 'L87 marker' in messages[2]['error'] and messages[3]=={'calls':1,'remaining':0} and messages[4]['value'] is not None and messages[5]=={'calls':2,'remaining':0}, messages
print('IPC real child, ready, one EIO on first consume, second succeeds, call count 2 remaining 0, quit: PASS')
