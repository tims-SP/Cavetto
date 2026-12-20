"""Actual Node vs optimized Cavetto Core, identical frameworks/clients.
No success if client or resource-revocation witness fails."""
import argparse, json, os, pathlib, queue, subprocess, tempfile, threading, time
root=pathlib.Path(__file__).resolve().parents[2]
tools=root/'tools/node-compat'
parser=argparse.ArgumentParser()
parser.add_argument('--binary',type=pathlib.Path,default=root/'crates/cavetto-spidermonkey/target/release/examples/node_server')
parser.add_argument('--output',type=pathlib.Path,default=root/'results/node-compat/r5.json')
parser.add_argument('--count',type=int,default=1000)
parser.add_argument('--tls-fixture',type=pathlib.Path,help='Prebuilt node_tls_fixture example')
parser.add_argument('--tls-key',choices=['rsa','ecdsa'],default='rsa')
parser.add_argument('--frameworks',nargs='+',default=['express','koa','ws'])
parser.add_argument('--protocols',nargs='+',default=['http','https'])
args=parser.parse_args()
results=[]
def listen_counters():
 try:
  lines=pathlib.Path('/proc/net/netstat').read_text().splitlines()
  for i,line in enumerate(lines):
   if line.startswith('TcpExt:') and 'ListenOverflows' in line:
    return {k:int(v) for k,v in zip(line.split()[1:],lines[i+1].split()[1:]) if k in ('ListenOverflows','ListenDrops','TCPReqQFullDrop')}
 except (OSError,ValueError,IndexError):pass
 return {}
args.output.parent.mkdir(parents=True,exist_ok=True)
def ready(p):
 lines=queue.Queue()
 def consume():
  for line in p.stdout:
   lines.put(line)
  lines.put(None)
 threading.Thread(target=consume,daemon=True).start()
 deadline=time.monotonic()+30
 while time.monotonic()<deadline:
  line=lines.get(timeout=max(.1,deadline-time.monotonic()))
  if line is None:raise RuntimeError('server exited before listening')
  try:v=json.loads(line)
  except ValueError:continue
  if v.get('status')=='LISTENING':return v['port'],lines
  if v.get('status')=='ERROR':raise RuntimeError(v)
 raise TimeoutError('listener not ready')
with tempfile.TemporaryDirectory() as tmp:
 tmp=pathlib.Path(tmp);cert=tmp/'server.pem';key=tmp/'server.key'
 if 'https' in args.protocols:
  manifest=root/'crates/cavetto-spidermonkey/Cargo.toml'
  generator = [str(args.tls_fixture.resolve())] if args.tls_fixture else [
    'cargo','run','--locked','--release','--manifest-path',str(manifest),
    '--features','node-compat','--example','node_tls_fixture','--']
  subprocess.run([*generator,str(tmp),args.tls_key],check=True)
 for protocol in args.protocols:
  for framework in args.frameworks:
   for engine in ['node','core']:
    work=tmp/f'{protocol}-{framework}-{engine}';work.mkdir()
    env={k:v for k,v in os.environ.items() if k not in ['BENCH_TLS','BENCH_TLS_CERT','BENCH_TLS_KEY']}
    env['BENCH_CONNECTIONS']=str(args.count)
    if protocol=='https':env.update(BENCH_TLS='1',BENCH_TLS_CERT=str(cert),BENCH_TLS_KEY=str(key))
    if engine=='core':cmd=[str(args.binary.resolve()),str(tools/'dist/bootstrap.js'),str(tools/f'dist/r5-{framework}.js'),str(work/'data'),str(work/'revoke')]
    else:cmd=['node',str(tools/f'r5-{framework}.cjs')]
    entry={'protocol':protocol,'framework':framework,'engine':engine,'status':'FAIL'}
    before_listen=listen_counters()
    with (work/'stderr').open('w+') as err:
     p=subprocess.Popen(cmd,env=env,stdout=subprocess.PIPE,stderr=err,text=True)
     try:
      port,lines=ready(p)
      client=tools/('r5-ws-client.cjs' if framework=='ws' else 'r5-client.cjs')
      c=subprocess.run(['node',str(client),str(port),framework]+([str(work/'revoke')] if engine=='core' else []),env=env,capture_output=True,text=True,timeout=90)
      if c.returncode!=0:raise RuntimeError(c.stderr or c.stdout)
      entry['client']=json.loads(c.stdout.strip().splitlines()[-1])
      if engine=='core':
       p.wait(timeout=15)
       if p.returncode!=0:raise RuntimeError(f'Core exit {p.returncode}')
       witness=None
       while True:
        line=lines.get(timeout=5)
        if line is None:break
        v=json.loads(line)
        if v.get('status')=='REVOKED':witness=v
       if not witness:raise RuntimeError('no revocation witness')
       for k in ['active_sockets','active_listeners','active_http_requests','queued_bytes','permission_handles']:
        if witness['native'][k]!=0:raise RuntimeError(f'not reclaimed without JS: {k}')
       if witness.get('post_close',{}).get('external_capacity')!=0:raise RuntimeError('external ArrayBuffer capacity not released after Core close')
       if witness['before']['peak_sockets']!=args.count:raise RuntimeError('physical socket admission count differs from actual concurrency; possible leak or double accounting')
       entry['core']=witness
      entry['status']='PASS'
     except Exception as e:
      entry['error']=str(e);err.flush();err.seek(0);entry['stderr']=err.read()[-4000:]
     finally:
      if p.poll() is None:p.terminate();p.wait(timeout=5)
      after_listen=listen_counters()
      entry["kernel_listen_delta"]={k:after_listen[k]-v for k,v in before_listen.items() if k in after_listen and after_listen[k]>=v}
      results.append(entry)
      args.output.write_text(json.dumps({'count':args.count,'tls_key':args.tls_key,'node':subprocess.check_output(['node','--version'],text=True).strip(),'results':results},indent=2))
      print(json.dumps(entry),flush=True)
if any(x['status']!='PASS' for x in results):raise SystemExit(1)
