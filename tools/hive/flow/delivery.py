"""Local delivery workflow. Changes come exclusively from versioned transforms.

The worker can only select enumerated alternatives. The same patch goes through
isolated host tests, architecture audit and an independent model review.
"""
from tree_paths import checkout_root
import json, os, re, subprocess as sp, stat, sys
from pathlib import Path
from graph import Action, Spec, Result, Flow, I, label, Halt, identity, encode
from workshop import Workshop, artifact, checked_log, exclusive, regular
from agents import N, digest, git, save, Invalid
from engine import atomic
from investigate import send, CONTRACT, BASE

TOOL_TARGETS=frozenset((
    'tools/cavetto-app.ts','tools/tests/test_sdk_build.mjs',
    'tools/project-dev.mjs','tools/tests/test_project_dev.mjs',
    'tools/tests/test_foundation_access.py',
    'tools/tests/test_xvfb_renderer.py',
    'tools/tests/test_settings_redux.mjs','tools/tests/test_settings_solid.mjs',
    'tools/package_interactive.py','tools/package_core.py','tools/tests/test_package_interactive.py',
    'tools/package_web.py','tools/rune_web_assets.py',
    'tools/tests/test_package_core.py','tools/tests/test_uikit_viewport.py',
    'tools/tests/test_web_app_storage.mjs','tools/tests/test_motion_host_baseline.py',
))

def accepted_path(p):
    return isinstance(p,str) and (p in TOOL_TARGETS or (
        bool(re.fullmatch(r'(?:tools/e2e|crates|apps|tests|packages|docs|platforms/web)/[a-zA-Z0-9_./-]+',p))
        and '..' not in p and str(Path(p))==p))

def proof(p):
    p=Path(p)
    if not p.resolve().is_relative_to(I.resolve()) or p.is_symlink() or not p.is_file():
        raise Halt('untrusted evidence path')
    return artifact(p)

def verify(item):
    p=I/item['path']
    if proof(p)!=item:raise Halt('evidence changed '+p.name)
    return p

def verify_all(value):
    if isinstance(value,dict):
        if set(value)=={'path','sha256'}:verify(value)
        for v in value.values():verify_all(v)
    if isinstance(value,list):
        for v in value:verify_all(v)

def updated(path,contents):
    mode=stat.S_IMODE(path.stat().st_mode)
    atomic(path,contents)
    path.chmod(mode)

def replace(text,old,new):
    if text.count(old)!=1:raise Halt('ambiguous transform')
    return text.replace(old,new)

def receipt(value,role):
    out=verify(dict(path=value['receipt'],sha256=value['sha256']))
    meta=json.loads(out.with_suffix('.meta.json').read_text())
    if meta.get('prompt_sha256')!=value['prompt'] or meta.get('role')!=role or meta.get('exit')!=0:
        raise Halt('mismatched assignment receipt')
    result=json.loads(out.read_text())
    if value.get('review',value.get('decision'))!=result:raise Halt('invalid assignment result')
    return out

def preflight(name,stage,revision,paths):
    path=checkout_root(I)/label(stage)
    if not path.exists():
        if git(N,'rev-parse','HEAD')!=revision or git(N,'status','--porcelain'):
            raise Halt('product changed')
        sp.run(['git','worktree','add','--quiet','--detach',str(path),revision],cwd=N,check=True,timeout=100)
    if git(path,'rev-parse','HEAD')!=revision or git(path,'status','--porcelain'):
        raise Halt('use a clean private checkout')
    log=I/'logs'/(label(name)+'-npm.log')
    if not (path/'node_modules').is_dir():
        with log.open('xb') as f:sp.run(['npm','ci','--no-fund','--no-audit'],cwd=path,stdout=f,stderr=sp.STDOUT,check=True,timeout=300)
    if not (I/'plans'/(name+'-worker')/'plan').exists():
        sp.run([I/'prep',name+'-worker',*sorted(paths)],cwd=path,env=dict(os.environ,N=str(path)),check=True,timeout=320)

class Delivery(Workshop):
    def __init__(self,recipe,name,revision,*,base=BASE,local=False,stage=None,origin=None):
        self.tag=label(name)
        self.r=recipe
        stage=label(stage or name)
        self.stage=checkout_root(I)/stage
        self.folder=I/'logs'/name
        self.folder.mkdir(exist_ok=True)
        self.revision,self.base,self.local=revision,base,local
        self.origin=label(origin) if origin else None
        self.paths=set(recipe.PATHS)
        if not self.paths or not all(map(accepted_path,self.paths)):
            raise Halt('no recipe for target')
        self.original={p:sp.check_output(['git','show',revision+':'+p],cwd=self.stage).decode() for p in self.paths}
        version=identity([Path(__file__).read_text(),Path(recipe.__file__).read_text(),Path(sys.modules['workshop'].__file__).read_text(),
                          CONTRACT,recipe.PATHS,recipe.CHECKS,stage,local,self.origin])
        def action(fn,*resources,remote=False):
            return Action(fn,remote=remote,resources=lambda _:tuple(resources),version=version)
        own='stage:'+stage
        self.tests=tuple(recipe.CHECKS)
        actions={'brief':action(self.brief,own),'develop':action(self.author,remote=not self.origin),
                 'candidate':action(self.candidate,own),'audit':action(self.audit,'cargo:mac'),
                 'review':action(self.independent,remote=True),'handoff':action(self.integrate,own,'product:local')}
        for k,resources in recipe.CHECKS.items():
            if label(k) in actions:raise ValueError('duplicate action')
            actions[k]=action(self.check,*resources)
        self.flow=Flow(I/'dispatch.db',self.tag,revision,base,actions,max_nodes=6+len(self.tests))
        requirements=('brief','develop','candidate','audit',*self.tests)
        jobs=[Spec('brief','brief',attempts=1),Spec('develop','develop',after=('brief',),attempts=3),
              Spec('candidate','candidate',after=('brief','develop'),attempts=1),
              *[Spec(k,k,after=('candidate',),attempts=1) for k in ('audit',*self.tests)],
              Spec('review','review',after=requirements,attempts=3,risk=5),
              Spec('handoff','handoff',after=(*requirements,'review'),attempts=1,risk=5)]
        self.flow.add(jobs)

    def prior(self,key):
        with self.flow.transaction() as c:
            row=c.execute("""SELECT j.result FROM job j JOIN flow_node n USING(id)
                 JOIN flow_run r ON r.name=n.run
                 WHERE j.id=? AND j.state='done' AND r.revision=? AND r.base=? AND r.state!='stale'""",
                 (self.origin+':'+key,self.revision,self.base)).fetchone()
        if not row:raise Halt('missing matching prior evidence')
        item=json.loads(row[0])
        verify_all(item)
        return item

    def brief(self,ctx):
        self.assert_scope(ctx)
        if self.origin:
            initial=self.prior('brief')
            if initial['files']!=sorted(self.paths) or initial['contract']!=self.r.CONTRACT or initial['goal']!=self.r.GOAL:
                raise Halt('prior scope differs')
            old=self.prior('candidate')
            self.assert_scope(ctx,old['patch'])
            if old['patch']!=old['candidate']['sha256'] or initial['baseline']!=self.r.baseline(self):
                raise Halt('prior inputs changed')
            return Result(dict(initial,origin=self.origin))
        if git(self.stage,'status','--porcelain'):raise Halt('non-clean task input')
        from assessment_gate import complete
        for side in ('master','worker'):
            d=I/'plans'/(self.tag+'-'+side)
            if not complete(d,self):raise Halt('incomplete '+side+' preflight')
        baseline=self.r.baseline(self)
        verify_all(baseline)
        return Result(dict(baseline=baseline,plan=proof(d/'plan'),audit=proof(d/'audit'),files=sorted(self.paths),
                           goal=self.r.GOAL,contract=self.r.CONTRACT))

    def author(self,ctx):
        self.assert_scope(ctx)
        verify_all(ctx.inputs['brief'])
        if self.origin:
            previous=self.prior('develop')
            receipt(previous,'develop')
            content=self.r.transform(self.original,previous['decision'])
            if previous['content']!=identity(content) or any(regular(self.stage/p,self.stage)!=content[p] for p in self.paths):
                raise Halt('candidate not reproducible')
            return Result(dict(previous,origin=self.origin))
        prompt=self.r.GOAL+'\n'+self.r.CONTRACT+'\n'+self.r.proposal(self,ctx.inputs['brief']['baseline'])
        obj,stamp=send(ctx,self.stage,prompt,self.tag,'develop')
        content=self.r.transform(self.original,obj)
        if set(content)!=self.paths:raise Halt('unexpected output paths')
        return Result(dict(decision=obj,content=identity(content),**stamp))

    def candidate(self,ctx):
        self.assert_scope(ctx)
        dev=ctx.inputs['develop']
        receipt(dev,'develop')
        content=self.r.transform(self.original,dev['decision'])
        if identity(content)!=dev['content'] or set(content)!=self.paths:raise Halt('proposal drift')
        for p in sorted(content):
            if regular(self.stage/p,self.stage) not in (self.original[p],content[p]):raise Halt('stage changed')
            if self.original[p]==content[p]:raise Halt('empty change')
        for p in sorted(content):updated(self.stage/p,content[p])
        self.assert_scope(ctx)
        git(self.stage,'diff','--check')
        raw=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary','HEAD','--',*sorted(self.paths)],cwd=self.stage)
        path=self.folder/(ctx.token+'.patch')
        with path.open('xb') as f:f.write(raw)
        return Result(dict(patch=digest(raw),candidate=proof(path),files=sorted(content)))

    def check(self,ctx):
        patch=ctx.inputs['candidate']['patch']
        self.assert_scope(ctx,patch)
        verify_all(ctx.inputs['candidate'])
        data=self.r.check(self,ctx)
        if not data.get('passed') or not data.get('evidence'):raise Halt('missing verification')
        verify_all(data)
        self.assert_scope(ctx,patch)
        return Result(dict(patch=patch,outcome=data))

    def independent(self,ctx):
        patch=ctx.inputs['candidate']['patch']
        self.assert_scope(ctx,patch)
        verify_all(ctx.inputs)
        receipt(ctx.inputs['develop'],'develop')
        diff=checked_log(ctx.inputs['candidate']['candidate'])
        if any(ctx.inputs[k]['patch']!=patch for k in self.tests+('audit',)):raise Halt('different candidate')
        data=[ctx.inputs[k]['outcome']['summary'] for k in self.tests]
        prompt=f"""独立复核此项局部增量。不得批准合并或宣称亲自运行，核查原始验收条件、边界、持久化和可能回归。具体阻塞给 repair。只返回 {{"verdict":"pass 或 repair","blocking":[],"reason":"具体证据和依据","limits":["证据未覆盖的部分"]}}。
{self.r.GOAL}
{self.r.CONTRACT}
起点 {str(ctx.inputs['brief']['baseline'].get('summary',''))[:950]}
真实验证摘要 {json.dumps(data,ensure_ascii=False)[:2000]}
差异
{diff}
相关调用
{self.r.context(self)}"""
        obj,stamp=send(ctx,self.stage,prompt,self.tag,'review')
        if obj.get('verdict')=='repair' and obj.get('blocking'):raise Halt('repair request '+stamp['receipt'])
        if obj.get('verdict')!='pass' or obj.get('blocking')!=[] or not isinstance(obj.get('reason'),str) or len(obj['reason'])<8 or not isinstance(obj.get('limits'),list):
            raise Invalid('review not valid')
        self.assert_scope(ctx,patch)
        return Result(dict(review=obj,patch=patch,**stamp))

    def integrate(self,ctx):
        results=ctx.inputs
        package=results['candidate']
        patch=package['patch']
        self.assert_scope(ctx,patch)
        verify_all(results)
        review=results['review']
        author=results['develop']
        if receipt(author,'develop')==receipt(review,'review') or review['prompt']==author['prompt']:
            raise Halt('no independent review')
        if review['review']['verdict']!='pass' or review['review']['blocking']!=[]:
            raise Halt('review unresolved')
        if any(results[k]['patch']!=patch for k in self.tests+('audit','review')):raise Halt('patch drift')
        if not all(results[k]['outcome']['passed'] is True for k in self.tests):raise Halt('test failure')
        raw=verify(package['candidate']).read_bytes()
        if digest(raw)!=patch:raise Halt('invalid patch')
        report=dict(base=self.base,revision=self.revision,results=results,merge=False,
                    pending=results['audit']['pending'],goal=self.r.GOAL)
        if self.local:
            report['local_commit']=self.publish(ctx,raw,patch)
        out=self.folder/(ctx.token+'-handoff.json')
        save(out,report)
        return Result(dict(local=report.get('local_commit'),summary=proof(out),pending=report['pending'],merge=False))

    def publish(self,ctx,raw,patch):
        with exclusive('product-local'):
            if (git(N,'rev-parse','HEAD')!=self.revision or git(N,'status','--porcelain') or
                git(N,'branch','--show-current')!='iterate/20261224-resume' or not ctx.alive()):
                raise Halt('product moved; revalidation required')
            if getattr(self,'created',()):
                from additions import check_before
                check_before(N,self.original,self.created)
            elif any(regular(N/p,N)!=self.original[p] for p in self.paths):raise Halt('local changes')
            sp.run(['git','apply','--check','--index','-'],cwd=N,input=raw,check=True,timeout=30)
            # The writer lease cannot be handed off or superseded during publication.
            with self.flow.transaction() as c:
                import time
                if self.flow._run(c)['state']!='open' or not c.execute(
                    "SELECT 1 FROM job WHERE id=? AND state='running' AND token=? AND until_time>?",
                    (self.tag+':'+ctx.name,ctx.token,time.time()+20)).fetchone():raise Halt('write fence')
                if git(N,'rev-parse','HEAD')!=self.revision or git(N,'status','--porcelain'):raise Halt('product changed')
                if getattr(self,'created',()):check_before(N,self.original,self.created)
                save(self.folder/(ctx.token+'-intent.json'),dict(parent=self.revision,patch=patch,files=sorted(self.paths)))
                sp.run(['git','apply','--index','-'],cwd=N,input=raw,check=True,timeout=8)
                applied=sp.check_output(['git','diff','--cached','--no-ext-diff','--no-textconv','--binary','HEAD'],cwd=N,timeout=5)
                if raw!=applied or git(N,'diff','--name-only'):raise Halt('concurrent changes during publication')
                git(N,'diff','--cached','--check')
                sp.run(['git','-c','user.name=Cavetto Local Swarm','-c','user.email=swarm@localhost',
                        'commit','--only','--quiet','-m',self.r.MSG,'--',*sorted(self.paths)],check=True,cwd=N,timeout=8)
                commit=git(N,'rev-parse','HEAD')
                if git(N,'rev-parse',commit+'^')!=self.revision:raise Halt('unexpected parent')
                final=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary',self.revision,commit],cwd=N)
                if raw!=final:raise Halt('commit mismatch')
                return commit
