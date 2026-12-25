"""Cross-check two independent manager fixtures on a pinned Linux desktop build."""
import json,re,sys
from pathlib import Path
from graph import I,Halt,Flow,Action,Spec,Result,identity
from station import Registry
from ledger import snapshot
from agents import digest
from assessment_gate import complete
from delivery import verify,verify_all,proof
from manager_lane import seal,origin,check_gui,HEX,schedule
from engine import unique_object

def require(value,why):
    if not value:raise Halt(why)

def read(p):
    return json.loads(p.read_text(),object_pairs_hook=unique_object)
def subset(events,key):
    return [r for r in events if r['event']==key]
def single(events,key):
    v=subset(events,key)
    require(len(v)==1,'missing or duplicate '+key)
    return v[0]
def consistent(log,events,*,repair=False):
    rows=[json.loads(v,object_pairs_hook=unique_object) for v in log.read_text().splitlines() if v.startswith('{"event"')]
    if repair:
        other=rows[4:7]
        require([(r['event'],r['target'],r.get('version')) for r in other]==[
                    ('created','linux-manager-neighbor',None),('signed','linux-manager-neighbor',1),
                    ('signed','linux-manager-neighbor',2)] and
                len({r['sha256'] for r in other[1:]})==2 and all(re.fullmatch(HEX,r['sha256']) for r in other[1:]),
                'repair neighbor missing')
        require(all(r['target']=='linux-manager-repair' for r in events),'unexpected repair fixture')
        rows=rows[:4]+rows[7:]
    require(rows==events,'stdout and summary disagree')

def check_titles(rows):
    versions=[1,3,3,3]
    keys=['1-download','2-update','4-reinstall','5-reinstall']
    trust=single(rows,'provisioned')['publisher']
    require(re.fullmatch(HEX,trust),'invalid publisher')
    chain=[]
    for row in rows:
        tag=row['event']
        if tag=='frame' and '-title-' in row['image']:
            require(row['target']=='registry-manager','unexpected sampler')
            chain.append(row['image'])
        if tag in ('title-rendering','trusted-fingerprint'):
            require(row['target']=='registry-manager' and type(row['version']) is int,'title source')
            chain.append((tag,row['version']))
            if tag=='trusted-fingerprint':require(row['sha256']==trust,'different publisher')
    expected=[]
    for key,version in zip(keys,versions):
        expected.extend(['recipient-'+key+'-title-first.png','recipient-'+key+'-title-last.png',
                         ('title-rendering',version),('trusted-fingerprint',version)])
    require(chain==expected,'incomplete or unrelated title evidence')
    captures=subset(rows,'title-rendering')
    for v in captures:
        require(all(type(v[k]) is int for k in ('frames','first_gap_ms','max_gap_ms','span_ms')) and
                v['frames']>=2 and v['span_ms']>=3999 and 0<=v['first_gap_ms']<=v['span_ms'] and
                0<v['max_gap_ms']<=v['span_ms'] and v['invalid_at_ms'] is None and v['changed_ms']==[],
                'invalid sampling window')
        for key in ('first_widths','last_widths'):
            require(len(v[key])==2 and all(type(w) is int and 13<=w<=23 for w in v[key]),'missing title glyph')
    return dict(observations=sum(v['frames'] for v in captures),windows=len(captures),
                first_lag_ms=max(v['first_gap_ms'] for v in captures),max_gap_ms=max(v['max_gap_ms'] for v in captures))

def captured(report,events):
    """Match every PNG to its producer, including the non-manager screenshots."""
    refs={}
    def add(path,sha):
        require(re.fullmatch(r'[A-Za-z0-9_.-]+\.png',path) and re.fullmatch(HEX,sha),'invalid capture')
        require(refs.setdefault(path,sha)==sha,'inconsistent image')
    for v in events:
        if v['event'] in ('frame','reinstall-checked'):add(v['image'],v['sha256'])
        if v['event']=='painted':add(v['image'],v['screenshot_sha256'])
        if v['event']=='inspector-source':add('inspect-'+v['revision']+'.png',v['screenshot_sha256'])
        if v['event']=='trial-timeout':add('blank-trial.png',v['screenshot_sha256'])
    captures=events[-1]['developer_captures']
    require(set(captures)=={'linux','linux-saved','linux-reopened','web-build-failed','web-validation','web-restored'},'developer evidence changed')
    for k,h in captures.items():add(k+'.png',h)
    require(set(refs)=={f.name for f in report.parent.glob('*.png')},'incomplete screenshot set')
    out=[]
    for rel,sha in sorted(refs.items()):
        p=report.parent/rel
        require(p.resolve()==p and p.read_bytes().startswith(b'\x89PNG\r\n\x1a\n'),'not a local PNG')
        ref=proof(p)
        require(ref['sha256']==sha,'changed capture')
        out.append(ref)
    return out

def ecosystem(report,log,sha):
    data=read(report)
    rows=data['events']
    require(data['desktop_sha256']==sha and data['display']=='Xvfb' and data['input']=='X11 XTEST'
            and data['target']=='ecosystem' and not subset(rows,'failure'),'wrong desktop fixture')
    consistent(log,rows)
    lines=log.read_text().splitlines()
    require(lines[0]==sha+'  desktop' and lines[-1]=='Verified three signed downloads, downgrade rejection and desktop receipts',
            'unverified ecosystem replay')
    end=single(rows,'ecosystem-complete')
    require(rows[-1]==end and end['target']=='registry' and end['recipients']==['cli','desktop']
            and end['desktop_reinstalled'] is True,'handoff incomplete')
    pub=subset(rows,'published')
    require([x['version'] for x in pub]==[1,2,3] and [x['failing_trial'] for x in pub]==[False,True,False]
            and end['first_signed_sha256']==pub[0]['signed_sha256'],'release history mismatch')
    require([(x['version'],x['signed_sha256']) for x in subset(rows,'download-verified')]==
            [(pub[i]['version'],pub[i]['signed_sha256']) for i in (0,2)],'wrong desktop inputs')
    single(rows,'downgrade-rejected')
    done=single(rows,'downloaded-app-complete')
    require(done['versions']==[1,3] and done['restarts']==4 and done['app_removed'] is True and
            done['private_data_removed'] is True,'incomplete ordinary close')
    require([(x['session'],x['exit']) for x in subset(rows,'desktop-closed')]==
            [('recipient-'+str(i),0) for i in range(1,6)],'desktop still open')
    require([(x['version'],x['retained']) for x in subset(rows,'reinstall-checked')]==[(3,True),(3,False)],
            'missing reinstall comparison')
    require([x['version'] for x in subset(rows,'saved')]==[1,3],'save cycle missing')
    result=check_titles(rows)
    frames=captured(report,rows)
    return dict(task='M1-CJK',**result,frames=len(frames),events=len(rows),verdict='passed',
                evidence=[proof(report),proof(log),*frames])

def ordinary(report,log,sha):
    stats,refs=check_gui('ordinary',report,sha)
    rows=read(report)['events']
    consistent(log,rows)
    require(not subset(rows,'title-rendering'),'use dedicated Chinese fixture')
    fingerprints=subset(rows,'trusted-fingerprint')
    compact=single(rows,'compact')
    require([x['version'] for x in fingerprints]==[1,2,2,2] and (compact['width'],compact['height'])==(320,568)
            and all(x['sha256']==compact['fingerprint'] for x in fingerprints),'ordinary fixture mismatch')
    require([x['version'] for x in subset(rows,'saved')]==[1,2],'ordinary save missing')
    single(rows,'corrupt-copy-rejected')
    return dict(task='M1-INSTALL',events=len(rows),verdict='passed',evidence=[proof(log),*refs],**stats)


def original(registry,parent,name,files):
    from manager_repeat import restore
    spec=registry.load(name)
    require(tuple(spec.after)==(parent.name,) and spec.mode=='manager' and spec.revision==parent.revision
            and spec.base==parent.base,'manager declaration mismatch')
    folder=I/'plans'/'manager-review-7231-source'/name
    parts=[folder/k for k in files]
    _,build,cases=restore(name,parent)
    require(identity([parent.record(),build,*[p.read_text() for p in parts]])==spec.contract,'old contract mismatch')
    with snapshot(registry.db) as c:
        items=list(c.execute("""SELECT j.result FROM flow_run r JOIN flow_node n ON n.run=r.name JOIN job j USING(id)
            WHERE r.name=? AND r.revision=? AND r.base=? AND r.state='open' AND j.role='aggregate' AND j.state='done'""",
            (name,parent.revision,parent.base)))
    require(len(items)==1,'missing original acceptance')
    receipt=json.loads(items[0][0])
    verify_all(receipt)
    report=read(verify(receipt['evidence']))
    verify_all(report)
    require(report['build']==build and report['revision']==spec.revision and report['base']==spec.base and
            set(report['tests'])==set(cases) and all(x['case']==k and x['task']==cases[k] for k,x in report['tests'].items()),
            'manager inputs changed')
    return report,dict(sources=[proof(p) for p in parts],summary=receipt['evidence'],contract=spec.contract)

def source():
    from field_intake import evidence
    reg=Registry()
    tag='linuxmanager-7231'
    q=reg.load(reg.load(tag).after[0])
    field,_=evidence(q,reg)
    files=['manager_lane.py','manager_stage.sh','manager_run.sh']
    first,prior=original(reg,q,tag,files)
    portal,retry=original(reg,q,tag+'-portal',files+['manager_repeat.py'])
    require(first['source']==field==portal['source'],'wrong public source')
    build=first['build']
    logs=I/'logs'
    rerun=logs/'eco-7231-sealed.log'
    require([v.split()[0] for v in rerun.read_text().splitlines()]==[build[k] for k in ('manifest','binary','toolkit')],
            'build no longer matches')
    plans=[]
    for side in ('master','worker'):
        d=I/'plans'/('ecosystem-7231-'+side)
        require(complete(d,q),'missing ecosystem preflight')
        plans.extend(proof(d/k) for k in ('plan','work-sha','audit'))
    outcomes=portal['tests']
    require(outcomes['install']['verdict']=='failed' and outcomes['install']['reason']=='no Chinese title or publisher'
            and outcomes['repair']['verdict']=='passed','different initial result')
    for k in ('compact','catalog'):
        require(first['tests'][k]['verdict']=='passed','different ordinary result')
    refs=dict(original=prior,repeat=retry,field=field,build=build,ecosystem_plan=plans,build_check=proof(rerun))
    return q,refs,dict(catalog=first['tests']['catalog'],compact=first['tests']['compact'],**outcomes)

def gui_files(item):
    paths=[verify(e) for e in item['evidence']]
    reports=[p for p in paths if p.name=='summary.json']
    require(len(reports)==1 and reports[0].parent.with_suffix('.log') in paths,'missing GUI log')
    return reports[0],reports[0].parent.with_suffix('.log')

def checks():
    p,refs,observations=source()
    sha=refs['build']['binary']
    catalog=schedule(verify(observations['catalog']['evidence'][0]).read_text())
    for k in ('compact','repair'):
        report,log=gui_files(observations[k])
        stats,_=check_gui(k,report,sha)
        consistent(log,read(report)['events'],repair=k=='repair')
        require(stats==observations[k]['observed'],'different original measurement')
    full=ordinary(*gui_files(observations['install']),sha)
    root=I/'logs/ecosystem-7231-01'
    cjk=ecosystem(root/'summary.json',root.with_suffix('.log'),sha)
    return p,refs,catalog,full,cjk

def start():
    p,refs,obs=source()
    revision=p.revision
    sha=refs['build']['binary']
    folder=I/'logs/ecosystem-7231-01'
    frozen=[proof(folder/'summary.json'),proof(folder.with_suffix('.log'))]
    stamp=identity([refs,frozen,Path(__file__).read_text(),Path(__file__).with_name('manager_lane.py').read_text()])
    def replay(ctx):
        verify_all(refs);verify_all(frozen)
        if ctx.name=='chinese':return Result(ecosystem(verify(frozen[0]),verify(frozen[1]),sha))
        return Result(ordinary(*gui_files(obs['install']),sha))
    def aggregate(ctx):
        verify_all(ctx.inputs)
        current,inputs,cat,ordinary_run,chinese=checks()
        require(inputs==refs and current.record()==p.record() and
                ctx.inputs==dict(ordinary=ordinary_run,chinese=chinese),'changed experiment scope')
        return Result(dict(counts={'passed':2},verifications=2,skipped=[],failed=[],
            controls=dict(ordinary_frames=ordinary_run['frames'],ecosystem_frames=chinese['frames'],
                          samples=chinese['observations'],windows=chinese['windows'],max_gap_ms=chinese['max_gap_ms']),
            earlier_schedule=cat,inputs=refs,revision=revision,platform='Linux arm64 Xvfb CPU',merge=False))
    flow=Flow(I/'dispatch.db','manager-review-7231',revision,p.base,
              {'measure':Action(replay,version=stamp),'aggregate':Action(aggregate,version=stamp)},max_nodes=3,parallel=2)
    flow.add([Spec('ordinary','measure',{'task':'M1-INSTALL'},risk=5,attempts=1),
              Spec('chinese','measure',{'task':'M1-CJK'},risk=4,attempts=1),
              Spec('summary','aggregate',after=('ordinary','chinese'),risk=5,attempts=1)])
    return flow.run()

if __name__=='__main__':
    results=start()
    print(results)
    sys.exit(int(set(results.values())!={'done'}))
