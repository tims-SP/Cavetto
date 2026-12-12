import time,os,subprocess,json,statistics,re
control=open('rows.js').read()+'''
for(let n=0;n<11;n++){
 let t=performance.now();let v=work();let us=Math.round((performance.now()-t)*1000);
 console.log("run="+n+" sum="+v+" us="+us)
}'''
modes={'jit':['target/release/sm-probe'],'off':['target/release/sm-probe','--no-jit'],'node':['node','-e',control]}
runs={k:[] for k in modes}
for i in range(30):
 for j in range(3):
  k=list(modes)[(j+i)%3]
  start=time.perf_counter_ns()
  with subprocess.Popen(modes[k],stdout=subprocess.PIPE,text=True) as p:
   log=p.stdout.read()
   _,status,r=os.wait4(p.pid,0)
   p.returncode=os.waitstatus_to_exitcode(status)
  elapsed=(time.perf_counter_ns()-start)/1e6
  assert status==0 and log.count('sum=50184833 ')==11
  if k!='node':
   assert 'engine dropped' in log and 'debugger=7->42' in log and log.count('promise=42')==2
  runs[k].append(dict(wall_ms=elapsed,cpu_ms=(r.ru_utime+r.ru_stime)*1000,peak_kib=r.ru_maxrss,log=log.splitlines(),us=list(map(int,re.findall('sum=50184833 us=(\\d+)',log)))))
json.dump(runs,open('native.json','w'),indent=2)
for k,data in runs.items():
 print(k,[statistics.median(d[m] for d in data) for m in ('wall_ms','cpu_ms','peak_kib')],statistics.median(statistics.median(d['us'][1:]) for d in data))
