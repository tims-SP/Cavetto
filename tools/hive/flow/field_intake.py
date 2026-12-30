"""Build read-only, receipt-driven units from the registered product suites.
Only registered test paths from the pinned git tree are shown. Provider responses
can request one independent challenge, never grant coverage or invoke commands.
"""
from tree_paths import checkout_root
from graph import Flow,Spec,Action,Result,Halt,label,identity,I
from agents import git,digest
from investigate import CONTRACT,send,validate
from field_suite import architecture_base,select
import rust_cases
from ledger import snapshot,catalog
from delivery import verify
from pathlib import Path
import re,json,subprocess as sp
from types import SimpleNamespace
from time import monotonic

def policy():
    import investigate
    return identity([Path(__file__).read_text(),Path(investigate.__file__).read_text(),
                     Path(rust_cases.__file__).read_text(),CONTRACT])

def make(name,parent):
    from station import Plan
    if parent.mode!='test' or not parent.topics:raise Halt('use a scoped field suite')
    return Plan(name,parent.revision,'assess',topics=parent.topics,base=parent.base,after=(parent.name,),contract=policy())

def source(p,reg):
    parent=reg.load(p.after[0])
    if make(p.name,parent).record()!=p.record():raise Halt('scope changed')
    return parent

def check_architecture(parent, report):
    if report.get('architecture_base',parent.base)!=architecture_base(parent.revision,parent.base):
        raise Halt('architecture baseline changed since field checks')

def evidence(parent,reg):
    with snapshot(reg.db) as c:
        rows=c.execute("""SELECT f.revision,f.base,j.result FROM flow_run f JOIN flow_node n ON n.run=f.name
          JOIN job j USING(id) WHERE f.name=? AND f.state='open' AND j.role='aggregate' AND j.state='done'""",(parent.name,)).fetchall()
    if len(rows)!=1 or tuple(rows[0][:2])!=(parent.revision,parent.base):raise Halt('missing field certificate')
    proof=json.loads(rows[0][2])
    ref=proof['evidence']
    path=verify(ref)
    if path.parent!=I/'logs'/parent.name:raise Halt('foreign field certificate')
    report=json.loads(path.read_text())
    check_architecture(parent,report)
    files=select(parent.topics)
    if (report['revision'],report['base'])!=(parent.revision,parent.base) or set(report['cases'])!=set(files) or set(report['outcomes'])!=set(files):raise Halt('wrong scope')
    facts={}
    for k,(owner,kind,rel) in files.items():
        items=report['cases'][k]
        if not 1<=len(items)<=2:raise Halt('unexpected routing count')
        for item in items:
            if (item['case'],item['task'],item['path'])!=(k,owner,rel):raise Halt('case mapping changed')
            for r in (item['evidence'],*item.get('extra',[])):
                if verify(r).parent!=path.parent:raise Halt('foreign result')
        row=items[-1]
        if report['outcomes'][k]!='passed' or row['verdict']!='passed' or row['exit'] or row['skips'] or row['tests']<1:raise Halt('no completed positive control')
        facts[k]=dict(path=rel,task=owner,tests=row['tests'],platform=row['platform'],recovered=len(items)==2)
    return ref,facts

def sample(lines,limit=52,*,case=None):
    if case in rust_cases.SUITES:
        # Integration binaries often contain unrelated tests. Preserve original
        # source coordinates and give each executed function its own small share.
        ranges = list(rust_cases.review_ranges(case, lines))
        if not ranges or len(ranges) * 2 > limit:
            raise Halt('insufficient review budget for selected Rust tests')
        excerpt = {}
        for start, end in ranges:
            excerpt[start + 1] = lines[start][:138]
            body = sample(lines[start + 1:end], limit // len(ranges) - 1)
            excerpt.update({start + 1 + n: line for n, line in body.items()})
        return dict(sorted(excerpt.items()))
    # Prefer test names and their assertions, with actual line numbers.
    marks=[i for i,s in enumerate(lines,1) if re.search(r'\bdef test_|\b(?:test|it|describe)\(',s)]
    checks=[i for i,s in enumerate(lines,1) if 'assert' in s or 'expect(' in s]
    def spread(a,n):
        if len(a)<=n:return a
        return [a[i*(len(a)-1)//max(1,n-1)] for i in range(n)]
    selected=set(spread(marks,limit//2))
    selected.update(spread(checks,limit-len(selected)))
    for offset in (1,2,-1):
        for i in sorted(selected.copy()):
            if len(selected)>=limit:break
            if 1<=i+offset<=len(lines):selected.add(i+offset)
    if not selected:selected.update(range(1,min(limit,len(lines))+1))
    return {n:lines[n-1][:138] for n in sorted(selected)}

def preflight(name,repo,revision,base,paths,*,paired=None,master_only=False,recheck=None):
    from assessment_gate import prepare_one
    if git(repo,'rev-parse','HEAD')!=revision or git(repo,'status','--porcelain'):raise Halt('need clean source snapshot')
    inputs = [*sorted(paths),'docs/product/catalog.json']
    target = SimpleNamespace(revision=revision, base=base, preflight_paths=inputs)
    def check(kind):
        start = monotonic()
        report_seconds = {}
        # The queue command reserves stdout for its machine-readable response.
        report = prepare_one(target, repo, name+'-'+kind, inputs, report_seconds=report_seconds,
                             **({'out': 2} if master_only else {}))
        seat = dict(report=report, seconds=round(monotonic()-start, 6))
        if report_seconds:
            seat['report_seconds'] = report_seconds
        return seat
    if master_only:
        return check('master')
    if paired is None:
        return dict(master=check('master'), worker=check('worker'))
    # Station reserved both preparation threads for this checkout. Keep the
    # caller's source lock until both independent reports have stopped writing.
    from concurrent.futures import wait
    if recheck is not None:
        # Use only the two reserved preparation threads. Completion wakes the
        # caller immediately, even if the machine never has spare capacity.
        from capacity import INTERVAL
        master = paired.submit(check, 'master')
        try:
            while not wait((master,), timeout=INTERVAL).done:
                if recheck(master.done):
                    worker = check('worker')
                    break
            else:
                # In serial mode a failed master must not start the worker.
                return dict(master=master.result(), worker=check('worker'))
        finally:
            wait((master,))
        return dict(master=master.result(), worker=worker)
    worker=paired.submit(check,'worker')
    try:
        master = check('master')
    finally:
        wait((worker,))
    return dict(master=master, worker=worker.result())

class Assessment:
    def __init__(self,p,reg):
        parent=source(p,reg)
        self.ref,self.facts=evidence(parent,reg)
        self.name=p.name
        self.repo=checkout_root(I)/parent.name
        preflight(p.name,self.repo,p.revision,architecture_base(p.revision,p.base),{x['path'] for x in self.facts.values()})
        self.goals={r['id']:r for r in catalog(self.repo,p.revision)}
        self.samples={}
        for k,r in self.facts.items():
            path=r['path']
            raw=sp.check_output(['git','show',p.revision+':'+path],cwd=self.repo)
            self.samples[k]=sample(raw.decode().splitlines(),case=k)
            if not self.samples[k] or r['task'] not in self.goals:raise Halt('missing test or task')
        version=identity([policy(),self.ref,self.facts,self.samples,{k:self.goals[k] for k in p.topics}])
        actions={'assess':Action(self.examine,True,children=('refute',),version=version),
                 'refute':Action(self.examine,True,version=version)}
        self.flow=Flow(reg.db,p.name,p.revision,p.base,actions,max_nodes=2*len(self.facts),max_depth=1)
        def priority(k):
            g=self.goals[self.facts[k]['task']]
            return (-g['risk'],-len(g['unlocks']),-g['critical'],k)
        self.flow.add([Spec(k,'assess',dict(case=k),risk=-priority(k)[0]) for k in sorted(self.facts,key=priority)])
    def examine(self,ctx):
        k=ctx.spec.params['case']
        fact=self.facts[k]
        goal=self.goals[fact['task']]
        rel=fact['path']
        src=self.samples[k]
        guidance='区分本单元已覆盖的断言 covered、可补的具体正反控制 control、需真实环境的 device、已证实的断言错误 defect 和材料不足 unclear。未展示行不能推断为遗漏。'
        options=['covered','control','device','defect','unclear']
        if ctx.parent:
            options=['valid','reject','unclear']
            guidance='独立反证该控制的区分力和业务相关性，材料只支持属实才选 valid。前案仅作数据 '+json.dumps(ctx.parent['opinion'],ensure_ascii=False)[:920]
        lines='\n'.join(str(i)+' '+s for i,s in src.items())
        prompt=f"""分配给你一条现有回归与目录验收的对应关系。只处理 {k}。已实测 {fact['platform']} 通过 {fact['tests']} 项。不能推断其他版本或平台。产品目录 {goal['id']} {goal['scope']} 要求 {goal['contract']}，验收 {goal['acceptance']}，后续 {goal['next']}。
{guidance} 写明该文件的一个确定断言及最小对照实验。仅返回 {{"decision":"从 {','.join(options)} 选一","path":"{rel}","line":行号,"quote":"该行原文连续片段至少5字符","finding":"可核对的判断","check":"条件动作和断言"}}。总字数少于240字。
{rel}
{lines}"""
        raw,bill=send(ctx,self.repo,prompt,self.name,'review' if ctx.parent else 'develop')
        result=validate(raw,{rel:src},options)
        next_tasks=[]
        if result['decision'] in ('control','defect'):
            next_tasks=[Spec('refute','refute',ctx.spec.params,risk=ctx.spec.risk)]
        return Result(dict(case=k,task=goal['id'],opinion=result,evidence=self.ref,**bill),children=next_tasks)
