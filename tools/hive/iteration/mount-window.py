"""Exercise the packaged client in an isolated Linux desktop. XTEST is the sole input source."""
import sys,os,time,subprocess as sp,json,tempfile,hashlib,shutil,signal
from pathlib import Path
from PIL import Image
sys.path.insert(0,"/next/tools/e2e")
from project_x11 import desktop,desktop_env,X11
from project_sdk import require
from contextlib import contextmanager
binary=Path(os.environ.get('SIGNED_MOUNT_CLIENT','/next/target/debug/cavetto'))
provisioner=Path('/tmp/cavetto-pins-tools/make-profile')
out=Path(sys.argv[1])
out.mkdir(mode=0o700)
def digest(path): return hashlib.sha256(path.read_bytes()).hexdigest()
def log(event):
 print(json.dumps(event,ensure_ascii=False),flush=True)
 with (out/'evidence.jsonl').open('a') as stream: print(json.dumps(event,ensure_ascii=False),file=stream)
def persist(root):
 base=root/'profile'
 paths=sorted(path for path in base.rglob('*') if path.is_file() and ('tasks' in path.parts or 'registered-save' in path.name or 'article-' in path.name or 'documents' in str(path).lower()))
 return [{'path':str(p.relative_to(base)),'bytes':p.stat().st_size,'sha256':digest(p),'time_ns':p.stat().st_mtime_ns} for p in paths]
with tempfile.TemporaryDirectory() as tmp:
 work=Path(tmp)
 root=work/'fixture'
 sp.run([provisioner,root],check=True)
 policy=root/'policy.json'
 profile=root/'profile'
 missing=work/'unprovisioned'
 log(dict(elf=digest(binary),revision=Path('/tmp/next-revision').read_text().strip(),input='XTEST',desktop='Xvfb + xfwm4',uid=os.getuid()))
 verify=[binary,'--trusted-save-mounts',policy,'--data-dir',missing,'--check']
 report=sp.run(verify,text=True,capture_output=True,timeout=20)
 require(report.returncode==0 and 'Signed Save inputs verified' in report.stdout and not missing.exists(),'--check changed profile or rejected valid policy')
 pins=json.loads(policy.read_text())
 pins['receivers'][1]['publisher']='wrong'
 altered=root/'altered.json'
 altered.write_text(json.dumps(pins))
 report=sp.run([binary,'--check','--trusted-save-mounts',altered,'--data-dir',missing],text=True,capture_output=True,timeout=20)
 require(report.returncode!=0 and not missing.exists(),'--check accepted wrong publisher or touched data')
 log({'valid-check':True,'invalid-check-denied':True,'check-created-profile':False})
 with desktop(work,dict(os.environ,OMP_THREAD_LIMIT='1')) as session:
  env=dict(desktop_env(session),RUNE_CPU_FIRST='only',VK_DRIVER_FILES='/dev/null',OMP_THREAD_LIMIT='1')
  import pty
  master,slave=pty.openpty()
  try:
   negative=sp.run(verify[:-1],env=env,cwd=work,stdout=sp.PIPE,stderr=slave,text=True,timeout=30)
   negative.stderr=os.read(master,4096).decode()
  finally:os.close(slave);os.close(master)
  require(negative.returncode!=0 and 'Could not open your Cavetto workspace' in negative.stderr,'missing install unexpectedly launched')
  log(dict(missingRejected=negative.stderr.strip()[:245]))
  args=[binary,'--trusted-save-mounts',policy,'--data-dir',profile]
  managed=os.environ.get("PIN_MODE","standalone")!="standalone"
  if managed:args.append('--recover-after-crash')
  index=0
  restart=None
  if len(sys.argv)>2: actions=iter(json.loads(sys.argv[2]))
  else: actions=None
  while True:
   with (out/'client.log').open('a') as trace:
    child=sp.Popen(args,env=env,cwd=work,stdin=sp.DEVNULL,stdout=trace,stderr=trace)
    try:
     managed_pid=None
     if managed:
      def live_child():
       children=Path(f'/proc/{child.pid}/task/{child.pid}/children')
       for value in children.read_text().split():
        try:
         if os.path.samefile(f'/proc/{value}/exe',binary):return int(value)
        except (ProcessLookupError,FileNotFoundError):pass
       return None
      from project_sdk import until
      managed_pid=until(live_child,"direct supervised child",timeout=10)
      log({'supervised':True})
     window=X11(session,managed_pid or child.pid)
     time.sleep(.68)
     def frame(label):
      global index
      p=out/f'{index:02}-{label}.png'
      window.screenshot(p)
      with Image.open(p) as img: size=img.size
      log(dict(frame=p.name,sha256=digest(p),size=size))
      index+=1
     frame('open')
     while True:
      if actions is not None: raw=next(actions,'close')
      else: raw=input('action> ').strip()
      fields=raw.split()
      if not fields: continue
      cmd,*values=fields
      if managed_pid and cmd=='reopen':
       restart=persist(root)
       require(len(list((profile/'system/tasks').glob('*.committed')))==1,'expected committed result before interruption')
       require(managed_pid==live_child(),'managed child changed')
       os.kill(managed_pid,signal.SIGKILL)
       log(dict(action="crash",childExit='SIGKILL',persistence=restart))
       window=X11(session,child.pid)
       managed_pid=None
       time.sleep(.75)
       frame('recovered')
       continue
      if cmd in ['close','reopen','kill-reopen']:
       if cmd.startswith('kill'):child.kill()
       else:window.close()
       rc=child.wait(timeout=30)
       require(rc==(-signal.SIGKILL if cmd.startswith('kill') else 0),'abnormal exit '+str(rc))
       saved=persist(root)
       log({'action':cmd,'exit':rc,'persistence':saved})
       from foundation_exports import WELCOME_EXPORT
       import re
       expect_size,expect_hash=WELCOME_EXPORT
       copies=[r for r in saved if r['path'].startswith('apps/foundation/Documents/')]
       require(len(copies)==1 and copies[0]['bytes']==expect_size and copies[0]['sha256']==expect_hash,'copy digest or count')
       tasks=[p for p in (profile/'system/tasks').glob('*.json')]
       require(len(tasks)==1,'unexpected task count')
       task=json.loads(tasks[0].read_text())
       require(task['provider']['app']=='org.example.archive' and task['caller']['app']=='staging-board','recipient changed')
       require(tasks[0].with_suffix('.committed').is_file() and (profile/'system/presentation/registered-save.json').is_file(),'registration missing')
       if restart is not None:require(saved==restart,'restart changed task, commit, receipt or file contents or modification time')
       log({'verified':True,'owner':task['provider']['app'],'files':len(copies),'tasks':len(tasks),'unchanged':restart is not None})
       restart=saved
       break
      if cmd=='stats':
       log({'persistence':persist(root)})
       continue
      if cmd=='click':
       x,y=map(int,values[:2]); window.click(x,y)
      elif cmd=='key':window.key(*values)
      elif cmd=='resize':window.resize(*map(int,values))
      elif cmd=='wait':time.sleep(float(values[0]))
      elif cmd=='frame':pass
      else: raise ValueError('bad action')
      log({'action':raw})
      time.sleep(.65)
      frame(cmd)
     if cmd=='close':break
    finally:
     if child.poll() is None:
      child.terminate()
      try:child.wait(timeout=10)
      except sp.TimeoutExpired:child.kill();child.wait(timeout=10)
