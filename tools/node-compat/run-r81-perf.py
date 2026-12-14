#!/usr/bin/env python3
"""Paired end-to-end R8.1 benchmark: pinned npm and actual Core, same runner."""
import json, os, pathlib, statistics, subprocess, tempfile
root=pathlib.Path(__file__).resolve().parents[2]
here=root/'tools/node-compat'
exe=root/'crates/cavetto-spidermonkey/target/release/examples/node_async'
runs=[]
for i in range(5):
    with tempfile.TemporaryDirectory(prefix='r81-') as d:
        cmds=[('Node',['node',str(here/'r81-cipher.cjs')]),
              ('Core',[str(exe),str(here/'dist/bootstrap.js'),str(here/'dist/r81-cipher.js'),d])]
        if i%2:cmds.reverse()
        for platform,cmd in cmds:
            r=subprocess.run(cmd,cwd=root,env=dict(os.environ,BENCH_DENY='1'),capture_output=True,text=True,timeout=45,check=True)
            result=json.loads(next(x for x in r.stdout.splitlines() if x.startswith(('result=','{"status":'))).removeprefix('result='))
            assert result['status']=='PASS' and result['concurrent']==1000 and result['nodeJose'],result
            runs.append(dict(engine=platform,round=i+1,stream_ms=result['stream_ms'],jose_ms=result['jose_ms'],large_batch_ms=result['large_batch_ms'],elapsed_ms=result['elapsed_ms'],**result['batch_ms']))
keys=['stream_ms','AES-CBC','AES-CTR','AES-GCM','large_batch_ms','jose_ms','elapsed_ms']
print(json.dumps(dict(scope='Same Linux release Core and stock Node, 5 alternating whole-workload rounds; timings include JS, provider and scheduling, not isolated primitives.',runs=runs,median={engine:{k:statistics.median(x[k] for x in runs if x['engine']==engine) for k in keys} for engine in ['Node','Core']}),indent=2))
