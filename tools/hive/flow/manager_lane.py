"""Pinned, offline, real Linux manager acceptance. No remote process supplies shell inputs."""
import json,re,subprocess as sp
from collections import Counter
from pathlib import Path
from graph import I,Halt,Spec,Flow,Action,Result,identity,encode
from delivery import proof,verify_all
from agents import digest,git
from field_intake import evidence
from assessment_gate import complete
from manager_repeat import restore
ROOT=Path(__file__).resolve().parent
CASES={'install':'M1-CJK','compact':'M1-INSTALL','catalog':'M5-CATALOG','repair':'M5-REPAIR'}
HEX=r'[0-9a-f]{64}'
def seal(name,parent):
    if not re.fullmatch('linuxmanager-[a-f0-9]{4,12}',name) or not parent.revision.startswith(name.split('-')[-1]):raise Halt('wrong revision tag')
    if parent.mode!='test' or 'M1-INSTALL' not in parent.topics:raise Halt('no same-source installation checks')
    refs=[]
    for side in ('master','worker'):
        d=I/'plans'/(name+'-'+side)
        if not complete(d,parent):raise Halt('missing manager preflight')
        refs.extend(proof(d/p) for p in ('work-sha','plan','audit'))
    f=I/'logs'/(name+'-stage.log')
    lines=f.read_text().splitlines()[-3:]
    keys=['manager.sha256','desktop','/tmp/flow-kit-e951/cavetto-dev/SHA256SUMS']
    if len(lines)!=3 or any(not re.fullmatch(HEX+'  '+re.escape(k),v) for k,v in zip(keys,lines)):
        raise Halt('unverified manager build')
    refs.append(proof(f))
    return dict(evidence=refs,**dict(zip(['manifest','binary','toolkit'],[v.split()[0] for v in lines])))
def plan(name,parent):
    from station import Plan
    _,build,_=restore(name,parent)
    stamp=identity([parent.record(),build,*[(ROOT/p).read_text() for p in ('manager_lane.py','manager_stage.sh','manager_run.sh','manager_repeat.py')]])
    return Plan(name,parent.revision,'manager',base=parent.base,after=(parent.name,),contract=stamp)
def origin(p,registry):
    parent=registry.load(p.after[0])
    if plan(p.name,parent).record()!=p.record():raise Halt('manager inputs changed')
    return parent
def schedule(text):
    cases=['requests_during_a_scan_trigger_one_follow_up','a_slow_scan_respects_the_full_interval_after_completion','immediate_failure_backs_off_until_a_new_request']
    if '3 passed; 0 failed; 0 ignored;' not in text or any('scan_schedule_tests::'+k+' ... ok' not in text for k in cases):
        raise Halt('registry schedule checks incomplete')
    return dict(tests=3,frames=0,clicks=0)
def check_gui(key,report,sha):
    data=json.loads(report.read_text())
    rows=data['events']
    if not rows or data['desktop_sha256']!=sha or data['display']!='Linux Xvfb' or any(v['event']=='failure' for v in rows):
        raise Halt('manager evidence mismatch')
    end=rows[-1]
    flags=('exact_repair','disabled_preserved','both_notes_restored') if key=='repair' else ('private_data_removed','app_removed')
    if end['event']!='complete' or end.get('desktop_exit')!=0 or not all(end.get(k) is True for k in flags):raise Halt('missing manager postcondition')
    evidence=[proof(report)]
    frames=set()
    for row in rows:
        if row['event']!='frame':continue
        f=row['image']
        if not re.fullmatch(r'[-A-Za-z0-9_.]+\.png',f):raise Halt('invalid screenshot name')
        ref=proof(report.parent/f)
        if ref['sha256']!=row['sha256'] or not (report.parent/f).read_bytes().startswith(b'\x89PNG\r\n\x1a\n'):
            raise Halt('invalid manager screenshot')
        frames.add(f);evidence.append(ref)
    clicks=sum(v['event']=='click' for v in rows)
    if not frames or not clicks:raise Halt('no window evidence')
    titles=[v for v in rows if v['event']=='title-rendering']
    if key=='install':
        if not titles or not any(v['event']=='trusted-fingerprint' for v in rows):raise Halt('no Chinese title or publisher')
        if any(not any(f.endswith('-title-'+k+'.png') for f in frames) for k in ('first','last')):raise Halt('missing samples')
        for title in titles:
            if title['frames']<2 or title['span_ms']<3999 or title['invalid_at_ms'] is not None:raise Halt('invalid capture')
            for widths in (title['first_widths'],title['last_widths']):
                if len(widths)!=2 or not all(13<=v<=23 for v in widths):raise Halt('missing glyphs')
    return dict(tests=1,frames=len(frames),clicks=clicks,observations=sum(x['frames'] for x in titles),
                title_rows=[{k:x[k] for k in ['frames','span_ms','first_gap_ms','max_gap_ms','first_widths','last_widths']} for x in titles]),evidence

class Manager:
    def __init__(self,p,registry):
        parent=origin(p,registry)
        self.ref,_=evidence(parent,registry)
        self.name=p.name
        self.physical,self.build,self.cases=restore(p.name,parent)
        self.stage=I/'logs'/p.name
        self.stage.mkdir(exist_ok=True)
        actions={'exercise':Action(self.trial,resources=lambda s:('docker:next','cargo:linux') if s.params['case']=='catalog' else ('linux:display',),
                           version=p.contract,timeout=1080),'aggregate':Action(self.aggregate,version=p.contract)}
        self.flow=Flow(registry.db,p.name,p.revision,p.base,actions,max_nodes=5,parallel=2)
        self.flow.add([Spec(k,'exercise',dict(case=k,task=t),attempts=1,risk=5 if k!='compact' else 4) for k,t in self.cases.items()]
            +[Spec('summary','aggregate',after=tuple(self.cases),attempts=1,risk=5)])
    def trial(self,ctx):
        key=ctx.spec.params['case']
        if key not in CASES or not re.fullmatch('[0-9a-f]{32}',ctx.token) or not ctx.alive():raise Halt('invalid physical trial')
        verify_all(self.build);verify_all(self.ref)
        path=self.stage/(key+'-'+ctx.token+'.log')
        root=self.stage/(key+'-'+ctx.token)
        cmd=[I/'run','dx','bash','-s','--',self.physical,ctx.revision,self.build['manifest'],key,ctx.token]
        try:
            with path.open('xb') as out,(ROOT/'manager_run.sh').open('rb') as script:
                proc=sp.run(cmd,stdout=out,stderr=sp.STDOUT,stdin=script,timeout=945)
            code=proc.returncode
        except sp.TimeoutExpired:code=124
        text=path.read_text(errors='replace')
        refs=[proof(path)]
        if key!='catalog':
            cp=sp.run([I/'run','docker','cp','cavetto-p0:/tmp/manager-'+ctx.token+'/report',root],capture_output=True,timeout=75)
            if cp.returncode and not code:code=cp.returncode
        observation={}
        reason=''
        if code:reason='tool exit '+str(code)
        elif self.build['binary']+'  desktop' not in text:reason='missing executable digest'
        else:
            try:
                if key=='catalog':observation=schedule(text)
                else:
                    observation,extra=check_gui(key,root/'summary.json',self.build['binary'])
                    refs.extend(extra)
            except (Halt,KeyError,ValueError,OSError,TypeError) as exc:
                reason=str(exc)[:94] if isinstance(exc,Halt) else type(exc).__name__
        if reason and root.is_dir():
            refs.extend(proof(p) for p in sorted(root.iterdir()) if p.name=='summary.json' or p.suffix=='.png')
        return Result(dict(case=key,task=CASES[key],platform='Linux ARM64 CPU X11' if key!='catalog' else 'Linux ARM64',
                verdict='failed' if reason else 'passed',reason=reason,observed=observation,evidence=refs))
    def aggregate(self,ctx):
        verify_all(self.build);verify_all(self.ref);verify_all(ctx.inputs)
        if set(ctx.inputs)!=self.cases.keys() or any(v['case']!=k for k,v in ctx.inputs.items()):raise Halt('missing manager receipts')
        counts=Counter(v['verdict'] for v in ctx.inputs.values())
        failed=[k for k,v in ctx.inputs.items() if v['verdict']!='passed']
        out=self.stage/(ctx.token+'.json')
        with out.open('x') as f:f.write(encode(dict(revision=ctx.revision,base=ctx.base,build=self.build,tests=ctx.inputs,source=self.ref)))
        totals={k:sum(v['observed'].get(k,0) for v in ctx.inputs.values()) for k in ('tests','frames','clicks','observations')}
        return Result(dict(counts=dict(counts),failed=failed,skipped=[],controls=totals,verifications=totals['tests'],
                           inputs=self.build,evidence=proof(out)))
