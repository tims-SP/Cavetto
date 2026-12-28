"""Verify the collected inotify receipts. Reading the original run is optional."""
import argparse
from hashlib import sha256
import json
from pathlib import Path

def digest(path):
    return sha256(path.read_bytes()).hexdigest()

def require(ok, label):
    if not ok:
        raise ValueError(label)

def verify(root, original=None):
    data=json.loads((root/'polling.json').read_text())
    require([r['run'] for r in data['runs']]==['polling1','polling2'],'two receipts required')
    for run in data['runs']:
        check({**data,**run},original)

def check(data,original):
    events=data['events']
    diagnostic=data['run']=='polling1'
    require(data['exit']==int(diagnostic),'driver exit')
    require(data['diagnostic_only']==diagnostic,'distinguish resource guard from host exit')
    print(data['run'],'driver exit',data['exit'],'desktop exit',events[-1]['desktop_exit'])
    rows=lambda name:[r for r in events if r['event']==name]
    require(data['revision']=='38534cf7f33e95603ac70acca93c749ed4f908f6','wrong release')
    require(data['desktop_sha256']=='76c2a0ae8a27d1d4f09bc482155fdb07ce6940638d7f549ccf9ed003cea5b56f','wrong ELF')
    require(events[-1]['event']=='complete' and not rows('failure'),'incomplete')
    require(not events[-1]['queue_overflow'] and events[-1]['desktop_exit']==0,'overflow or abnormal exit')
    (watch,)=rows('private-watch')
    require(watch['started_before_shell'] and watch['cloexec'],'inherited observer')
    require(events.index(watch)<events.index(rows('window')[0]),'monitor order')
    checks=[('before-launch','status',True),('after-launch','status',True),('disable','disable',False),
            ('disabled-confirmed','status',False),('enable','enable',True),('restored-confirmed','status',True),
            ('before-close','status',True),('after-close','status',True)]
    require([(r['stage'],r['operation'],r['enabled']) for r in rows('control')]==checks,'writer controls')
    expected=['before-launch','after-launch','enabled','disable','disabled-confirmed','disabled',
              'enable','restored-confirmed','restored','before-close','after-close']
    windows=rows('notification-window')
    require([r['stage'] for r in windows if r['kind']!='transition']==expected,'incorrect order')
    by_stage={r['stage']:r for r in rows('read-only-polls')}
    require(list(by_stage)==['enabled','disabled','restored'],'stable windows')
    require(all(e['open_balance']==0 and not e['overflow'] for e in windows),'observer result')
    require(rows('control')[0]['stage']=='before-launch' and rows('control')[-1]['stage']=='after-close','order')
    require(events.index(rows('control')[0])<events.index(rows('window')[0])<events.index(rows('control')[1]),'launch controls')
    require(events.index(rows('control')[-2])<events.index(rows('closed')[0])<events.index(rows('control')[-1]),'close controls')
    closed=0
    for row in windows:
        stage=row['stage']
        require(row['overflow'] is False and row['open_balance']==0,stage)
        times=[n[0] for n in row['events']]
        require(times==sorted(times) and all(0<=t<=row['ms'] for t in times),'timing')
        leases=[e for _,file,e in row['events'] if file=='lease']
        opens=leases.count('open')
        require(opens==row['lease_opens'] and leases.count('close-writer')==row['writer_closes'],stage)
        require(leases==['open','close-writer']*opens,'unbalanced lease events')
        if row['kind']=='positive-control':
            require(opens==1,'missing positive control')
            closed+=opens
        elif row['kind']=='stable':
            require(not leases,'lease file opened during a stable window')
            require([(file,e) for _,file,e in row['events']]==[('record','open'),('record','read'),('record','close-reader')]*4,'incomplete record polls')
            require([[times[i],times[i+2]] for i in range(0,12,3)]==by_stage[stage]['open_close_ms'],'wrong poll times')
            require(times[-1]-times[0]>=4000 and by_stage[stage]['enabled']==(stage!='disabled'),stage)
            print(stage,row['ms'],'ms',times[::3],'record reads, no lease events')
        else:
            require(row['kind']=='transition' and not leases,'unexpected observer phase')
    require(closed>=8,'not enough control writes')
    frame_map={e['image']:e['sha256'] for e in rows('frame')}
    for stage in ('enabled','disabled','restored'):
        require(frame_map[stage+'-start.png']==frame_map[stage+'-end.png'],'screen changed within stable phase')
    require(frame_map['enabled-start.png']!=frame_map['disabled-start.png'],'window did not visibly change')
    if original:
        run=original/data['run']
        require(digest(run/'summary.json')==data['raw_sha256'],'source report')
        require(int((run/'status').read_text())==data['exit'],'recorded exit')
        if diagnostic:
            log=(original/'polling1.log').read_text()
            require('size finish ' in log and log.rstrip().endswith('AssertionError: resource limit'),'resource guard')
        require(len(frame_map)==len(list(run.glob('*.png')))==10,'frame count')
        raw=json.loads((run/'summary.json').read_text())
        require(raw['version']==data['revision'] and raw['desktop_sha256']==data['desktop_sha256'],'source version')
        require(events==[{k:v for k,v in r.items() if k!='target'} for r in raw['events']],'event changes')
        for image,h in frame_map.items():
            require(Path(image).name==image and digest(run/image)==h,'PNG receipt')
        for script,h in data['driver_sha256'].items():
            require(Path(script).name==script and digest(original/script)==h,'driver')
    print(closed,'completed lease opens in positive controls,',len(frame_map),'frame receipts')

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--original',type=Path)
    verify(Path(__file__).resolve().parent,parser.parse_args().original)
