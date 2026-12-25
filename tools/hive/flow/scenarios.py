"""Run isolated behaviour contrasts against real, unchanged project tests.

A surviving contrast is a question about coverage. It is not an application bug.
None of these temporary source variants is eligible for a product commit.
"""
import os,json,tempfile,subprocess as sp,sys
from pathlib import Path
from collections import Counter
from graph import Flow,Action,Spec,Halt,Result,identity,label,I
from delivery import proof,verify,replace
from agents import git,digest,save
from investigate import BASE
from certify import checkout
from contrasts import RULES,TOPIC,SUITES,B,D,K,A,S,src,test
import contrasts

MARKERS={D:'PASS Books export:',K:'PASS Books shared Native/Web',B:'PASS Board application list:',S:'READER_SUBSCRIPTIONS_MODEL_OK'}
def subset(topics):
    if set(topics)-set(TOPIC.values()):raise Halt('no registered contrast for topic')
    return {k:r for k,r in RULES.items() if not topics or TOPIC[r[0]] in topics}

def verdict(rc,text,marker):
    if rc==0 and marker in text:return 'survived'
    if rc==1 and any(x in text for x in ['ERR_ASSERTION','AssertionError','Error: Invalid excerpt snapshot',
        'Error: Invalid Board','Error: Invalid Reader display references','Error: Enter up to 256 characters',
        'Error: Invalid board','Error: Board document','Error: Invalid collection size or duplicate entries']):return 'detected'
    return 'inconclusive'

class Scenarios:
    def __init__(self,name,revision,*,topics=(),linux=False,overlay=None):
        if linux:raise Halt('contrast variants stay in private application fixtures')
        self.name=label(name)
        self.rules=subset(topics)
        self.rev=revision
        self.folder=I/'logs'/name
        self.folder.mkdir(exist_ok=True)
        self.repo=repo=checkout(name,revision)
        inputs={src(mod) for mod in SUITES}|{test(mod) for mod in SUITES}
        inputs.update({'apps/foundation/board-document-transport.ts','apps/foundation/source-excerpt.ts','tests/fixtures/book-context.json','tools/run-ts.mjs'})
        inputs.update('platforms/web/cavetto-'+s+'.js' for s in ('foundation','video','video-static','builtin-access','board-item-intake'))
        args=sorted(inputs)
        self.content={p:sp.check_output(['git','show',revision+':'+p],cwd=repo).decode() for p in args}
        if overlay:
            if not set(overlay)<={test(m) for m in SUITES} or not all(type(s)==str for s in overlay.values()):
                raise Halt('only local registered tests may be changed in a contrast')
            self.content.update(overlay)
        self.overlay=identity(overlay or {})
        self.baselines=sorted({SUITES[r[0]] for r in self.rules.values()})
        for k,(mod,a,b,_) in self.rules.items():
            if self.content[src(mod)].count(a)!=1 or a==b:raise Halt('outdated contrast '+k)
        stamp=identity([BASE,revision,args,self.overlay])
        ready=I/'plans'/(name+'-variants')/'ready'
        if not ready.exists():
            sp.run([I/'prep',name+'-variants',*args],cwd=repo,env=dict(os.environ,N=str(repo)),check=True,timeout=380)
            ready.write_text(stamp)
        if ready.read_text()!=stamp:raise Halt('variant scope changed')
        version=identity([stamp,self.rules,Path(__file__).read_text(),Path(contrasts.__file__).read_text()])
        actions={'control':Action(self.check,version=version,timeout=125),'contrast':Action(self.check,version=version,timeout=125),
                 'aggregate':Action(self.aggregate,version=version)}
        self.pool=Flow(I/'dispatch.db',name,revision,BASE,actions,parallel=4,max_nodes=len(self.rules)+len(self.baselines)+1,max_depth=0)
        specs=[Spec('original-'+s,'control',{'case':s,'task':TOPIC[s],'path':test(s)},risk=5,attempts=1) for s in self.baselines]
        for k,(m,_,_,goal) in self.rules.items():
            specs.append(Spec(k,'contrast',{'case':k,'task':TOPIC[m],'path':test(m)},('original-'+SUITES[m],),risk=4,attempts=1))
        specs.append(Spec('summary','aggregate',after=tuple(self.rules),attempts=1))
        self.pool.add(specs)

    def check(self,ctx):
        original=ctx.spec.role=='control'
        key=ctx.spec.params['case']
        content=dict(self.content)
        if original:
            unit=mod=key
            goal='未修改源码的原始用例必须通过'
        else:
            mod,old,new,goal=self.rules[key]
            unit=SUITES[mod]
            baseline=ctx.inputs['original-'+unit]
            verify(baseline['evidence'])
            if baseline['verdict']!='passed' or baseline['test']!=digest(content[test(mod)].encode()):raise Halt('changed control')
            content[src(mod)]=replace(content[src(mod)],old,new)
        log=self.folder/(ctx.token+'-'+key+'.log')
        with tempfile.TemporaryDirectory(prefix='flow-contrast-') as tmp:
            root=Path(tmp)
            for p,body in content.items():
                dest=root/p
                dest.parent.mkdir(exist_ok=True,parents=True)
                dest.write_text(body)
            (root/'node_modules').symlink_to(self.repo/'node_modules',target_is_directory=True)
            with log.open('xb') as out:
                rc=sp.run(['node','tools/run-ts.mjs',test(mod)],cwd=root,env=dict(os.environ,npm_lifecycle_event='test:ts'),stdout=out,stderr=sp.STDOUT,timeout=80).returncode
            if any((root/p).read_text()!=body for p,body in content.items()):raise Halt('fixture changed')
        status=verdict(rc,log.read_text(errors='replace'),MARKERS[unit])
        if original:
            if status!='survived':raise Halt('original test failed '+log.name)
            status='passed'
        return Result(dict(goal=goal,case=key,task=TOPIC[mod],path=src(mod),verdict=status,
            evidence=proof(log),exit=rc,source=digest(content[src(mod)].encode()),test=digest(content[test(mod)].encode())))

    def aggregate(self,ctx):
        if set(ctx.inputs)!=set(self.rules) or git(self.repo,'status','--porcelain') or git(self.repo,'rev-parse','HEAD')!=self.rev:
            raise Halt('contrast evidence incomplete')
        for x in ctx.inputs.values():verify(x['evidence'])
        statuses={k:v['verdict'] for k,v in ctx.inputs.items()}
        p=self.folder/(ctx.token+'-summary.json')
        save(p,dict(revision=self.rev,base=BASE,overlay=self.overlay,cases=ctx.inputs))
        return Result(dict(counts=dict(Counter(statuses.values())),evidence=proof(p),controls=len(self.baselines),
                      failed=[k for k,r in statuses.items() if r=='inconclusive'],skipped=[],
                      candidates=[k for k,r in statuses.items() if r=='survived']))
    def summary(self):
        with self.pool.transaction() as c:
            info=c.execute('SELECT result FROM job WHERE id=? AND state=?',(self.pool.prefix+'summary','done')).fetchone()
        if not info:return dict(passed=False)
        data=json.loads(info[0])
        verify(data['evidence'])
        return dict(passed=not data['failed'],**data)
