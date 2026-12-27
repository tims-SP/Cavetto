"""Read-only observations for independently finished topics. A partial review is
not a prerequisite and cannot provide a replacement acceptance result."""
from tree_paths import checkout_root
from pathlib import Path
import subprocess as sp,json
from graph import Flow,Action,Spec,Halt,I,identity,label
from ledger import catalog,snapshot
from station import Plan
from field_suite import select
from field_intake import Assessment,check_architecture,policy,sample
from rechecks import details

def subset(parent,summary,*,root=I):
    if parent.mode!='test' or not parent.topics or not summary['skipped'] or summary['failed']:
        raise Halt('only a completed field run with a platform gap')
    scope,cases=details(root,parent.name,json.loads(parent.record()),summary)
    expected=select(parent.topics)
    if scope!={k:(p,t) for k,(t,_,p) in expected.items()}:raise Halt('test scope differs')
    omitted={scope[k][1] for k in summary['skipped']}
    topics=sorted(set(parent.topics)-omitted)
    if not topics:raise Halt('no independently completed topic')
    facts={}
    for k,(path,task) in sorted(scope.items()):
        if task not in topics:continue
        rows=cases[k]
        item=rows[-1]
        if item['verdict']!='passed':raise Halt('unresolved result')
        facts[k]=dict(path=path,task=task,tests=item['tests'],platform=item['platform'],recovered=len(rows)==2)
    return topics,facts

def assess(name,source,registry,*,root=I):
    parent=registry.load(source)
    with snapshot(registry.db) as c:
        rows=c.execute("""SELECT f.revision,f.base,j.result FROM flow_run f JOIN flow_node n ON n.run=f.name
             JOIN job j USING(id) WHERE f.name=? AND f.state='open' AND j.role='aggregate' AND j.state='done'
             AND NOT EXISTS(SELECT 1 FROM flow_node a JOIN job b USING(id) WHERE a.run=f.name AND b.state!='done')""",(source,)).fetchall()
    if len(rows)!=1 or tuple(rows[0][:2])!=(parent.revision,parent.base):raise Halt('missing completed parent')
    summary=json.loads(rows[0][2])
    topics,facts=subset(parent,summary,root=root)
    version=identity([parent.record(),summary,policy(),Path(__file__).read_text(),facts])
    return Plan(name,parent.revision,'sample',topics=topics,base=parent.base,observation=source,contract=version),parent,facts,summary['evidence']

def resolve(p,registry):
    correct,parent,facts,ref=assess(p.name,p.observation,registry)
    if correct.record()!=p.record():raise Halt('changed observation scope')
    return parent,facts,ref

class Sample:
    examine=Assessment.examine
    def __init__(self,p,registry):
        from assessment_gate import prepare
        from delivery import verify
        parent,self.facts,self.ref=resolve(p,registry)
        check_architecture(parent,json.loads(verify(self.ref).read_text()))
        prepare(p,parent)
        self.repo=checkout_root(I)/parent.name
        self.name=p.name
        self.goals={x['id']:x for x in catalog(self.repo,p.revision)}
        self.samples={}
        for k,data in self.facts.items():
            raw=sp.check_output(['git','show',p.revision+':'+data['path']],cwd=self.repo)
            self.samples[k]=sample(raw.decode().splitlines())
            if data['task'] not in self.goals or not self.samples[k]:raise Halt('missing topic')
        actions={'assess':Action(self.examine,True,children=('refute',),version=p.contract),
                 'refute':Action(self.examine,True,version=p.contract)}
        self.flow=Flow(registry.db,p.name,p.revision,p.base,actions,max_nodes=2*len(self.facts),max_depth=1)
        ranked=lambda k:self.goals[self.facts[k]['task']]
        order=sorted(self.facts,key=lambda k:(-ranked(k)['risk'],-len(ranked(k)['unlocks']),-ranked(k)['critical'],k))
        self.flow.add([Spec(k,'assess',dict(case=k),risk=ranked(k)['risk']) for k in order])

def split(registry,names,barriers,*,discover=False):
    from station import DB,declare
    if registry.db!=DB:return []
    out=[]
    with snapshot(registry.db) as c:
        rows=c.execute("""SELECT p.spec,p.stamp FROM flow_plan p WHERE json_extract(p.spec,'$.mode')='assess'""").fetchall()
    for spec,stamp in rows:
        p=Plan(**json.loads(spec))
        if (not discover and p.name not in names) or barriers.get(p.name)!={p.after[0]:'incomplete'}:continue
        if identity(spec)!=stamp or p.record()!=spec:raise Halt('invalid blocked assessment')
        child=p.name+'-local'
        if len(child)>54:child='partial-'+identity(spec)[:28]
        try:plan,_,_,_=assess(child,p.after[0],registry)
        except (OSError,KeyError,ValueError):continue
        declare(plan)
        out.append(child)
    return out
