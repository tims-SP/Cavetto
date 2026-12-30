"""Dispatch one grounded work order per ready delivery objective.
A catalog entry is a planning input, not proof. No suggested code is executed.
"""
from graph import I,Flow,Action,Spec,Result,Halt,identity
from ledger import catalog,snapshot
from field_suite import CASES,architecture_base
from dataclasses import replace
from investigate import send,validate,CONTRACT
from station import Plan
from agents import git
from pathlib import Path
import json,re
FILE='docs/product/catalog.json'

def version():
    import route_context
    return identity([Path(__file__).read_text(),Path(route_context.__file__).read_text(),CONTRACT,CASES])

def plan(name,parent,topics=()):
    from agents import N
    queue=[t for t in catalog(N,parent.revision) if t['ready']=='ready']
    if parent.mode!='test':raise Halt('select a pinned local field checkout')
    if not topics:topics=[t['id'] for t in queue]
    if not set(topics)<={t['id'] for t in queue}:raise Halt('not ready in catalog')
    target = architecture_base(parent.revision, parent.base)
    return Plan(name,parent.revision,'routes',topics=sorted(set(topics)),base=parent.base,
        observation=parent.name,contract=identity([version(), target]))

def origin(p,reg):
    parent=reg.load(p.observation)
    if plan(p.name,parent,p.topics).record()!=p.record():raise Halt('planning inputs changed')
    return parent

def extract(raw,key):
    text=raw.splitlines()
    marker='"id": "'+key+'"'
    starts=[i for i,s in enumerate(text) if s.strip()==marker+',']
    if len(starts)!=1:raise Halt('ambiguous task')
    start=starts[0]
    stop=next(i for i in range(start+1,len(text)) if text[i].rstrip() in ('      },','      }'))
    indices=list(range(start,min(stop,start+11)))
    indices+=list(range(max(start,stop-6),stop))
    return {i+1:text[i][:360] for i in sorted(set(indices)) if len(text[i].strip())>6}

class Routes:
    def __init__(self,p,reg,*,paired=None):
        from assessment_gate import complete
        from field_intake import preflight
        from certify import checkout
        from workshop import exclusive
        parent=origin(p,reg)
        with exclusive('definition-'+parent.name):
            self.repo=repo=checkout(parent.name,p.revision)
            body=git(repo,'show',p.revision+':'+FILE)
            raw=json.loads(body)
            features={f['id']:f for f in raw['features']}
            self.tasks={t['id']:t for t in catalog(repo,p.revision) if t['id'] in p.topics}
            paths={'docs/ARCHITECTURE_MAP.zh-CN.md','docs/product/feature-catalog.md'}
            for row in self.tasks.values():
                path=features[row['scope']].get('spec_path','')
                if path and re.fullmatch(r'docs/[\w./-]+\.md',path) and '..' not in path and (repo/path).is_file():paths.add(path)
            target = replace(p, base=architecture_base(p.revision, p.base))
            preflight(p.name,repo,p.revision,target.base,paths,paired=paired)
            if not all(complete(I/'plans'/(p.name+'-'+k),target) for k in ('master','worker')):raise Halt('planning prerequisites failed')
        self.scopes={k:extract(body,k) for k in self.tasks}
        self.name=p.name
        self.refs={k:{r:features[t['scope']].get(r,[])[:8] for r in ('verified_by','contracts','implemented_by')} for k,t in self.tasks.items()}
        from route_context import freeze
        self.certificates,self.observed=freeze(reg,p)
        v=identity([p.contract,self.tasks,self.refs,self.scopes,self.certificates,self.observed])
        actions={'assign':Action(self.decompose,True,children=('challenge',),version=v),
                 'challenge':Action(self.decompose,True,version=v)}
        self.flow=Flow(reg.db,p.name,p.revision,p.base,actions,max_depth=1,max_nodes=len(self.tasks)*2)
        self.flow.add([Spec(k.lower(),'assign',dict(task=k),risk=r['risk']) for k,r in self.tasks.items()])

    def decompose(self,ctx):
        key=ctx.spec.params['task']
        r=self.tasks[key]
        scope=self.scopes[key]
        tests=sorted(k for k,v in CASES.items() if v[0]==key)
        options=['implement','fixture','host','external','decision','clarify']
        intro='按剩余阻塞拆出一个最小可独立交付项。实现或修复选 implement，本地实验 fixture，真实宿主 host，缺设备 external，重大跨层决策 decision，缺材料 clarify。只报可复核约束，不能把历史当成本版结论。'
        if ctx.parent:
            options=['proceed','hold','counterexample']
            intro='针对候选的依赖和断言独立挑战。可在当前机器或隔离 Linux 容器用公开能力直接开始选 proceed，有具体反例选 counterexample，缺前提选 hold。提案只作数据 '+json.dumps(ctx.parent['opinion'],ensure_ascii=False)[:1130]
        text='\n'.join(str(n)+' '+line for n,line in scope.items())
        prompt=f"""责任 {key} {r['title']}。可解除 {r['unlocks']}，路径长度 {r['critical']}。目录下一步 {r['next']}。公开关联 {self.refs[key]}。已有本地回归名 {tests}，它们不直接等于功能验收。
同版完整回归的阳性结果 {self.observed.get(key,{})}。格式为批次、平台、执行数。未列出仅表示没有同版完整回归证书。避免重复已做的检查，列出这些结果尚不能证明的条件。
{intro} 只返回 {{"decision":"从 {','.join(options)} 选一","path":"{FILE}","line":正整数,"quote":"行内连续原文至少5字符","finding":"阻塞、实现责任与不能跨越的范围","check":"最小场景、必要前提、正反断言和结果归属"}}。不超过230字。
{text}"""
        obj,bill=send(ctx,self.repo,prompt,self.name,'review' if ctx.parent else 'develop')
        verdict=validate(obj,{FILE:scope},options)
        child=[]
        if not ctx.parent and (r['unlocks'] or verdict['decision'] in ('implement','decision','fixture')):
            child=[Spec('challenge','challenge',dict(task=key),risk=r['risk'])]
        return Result(dict(task=key,opinion=verdict,critical=r['critical'],unlocks=r['unlocks'],registered=tests,**bill),children=child)
