import json, re, statistics as st, os
def metric(rows):
    return st.median(st.median([int(re.search(r'us=(\d+)',l)[1]) for l in d['log'] if l.startswith('run=')][1:]) for d in rows)/1000
def gc(rows):
    return st.median(int(re.search(r'forced_gc_us=(\d+)', ' '.join(d['log']))[1]) for d in rows)/1000
for k,data in json.load(open('native.json')).items():
    assert len(data)==30
    print(k,'ms',metric(data),'peak MiB',st.median(d['peak_kib'] for d in data)/1024,'cpu ms',st.median(d['cpu_ms'] for d in data),'gc ms',gc(data) if k!='node' else '-')
for b in ['chromium','firefox','webkit']:
    data=json.load(open(b+'-runs.json'))
    for mode in ('on','off'):
        rows=[dict(d,log=d['logs']) for d in data if d['mode']==mode]
        assert len(rows)==3
        print(b,rows[0]['browser'],mode,'ms',metric(rows),'wasm MiB',st.median(d['memory'] for d in rows)/1048576,'gc ms',gc(rows),'runs',[metric([r]) for r in rows])
for f in ['engine.wasm','target/release/sm-probe']:
    if os.path.isfile(f):print(f,os.stat(f).st_size/1048576,'MiB')
