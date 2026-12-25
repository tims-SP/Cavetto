"""A finite, receipt-pinned dispatch from a tested field to real UI evidence."""
from tree_paths import checkout_root
import os,re,subprocess as sp,json
from collections import Counter
from pathlib import Path
from graph import I,Halt,Spec,Flow,Action,Result,identity,encode
from delivery import proof,verify_all
from investigate import send,validate,CONTRACT
from agents import git,digest
import host_cases as hc
from field_intake import evidence

def plan(name,parent):
    from station import Plan
    if parent.mode!='test' or not parent.topics:raise Halt('need a fixed field suite first')
    versions=[Path(__file__).read_text(),Path(hc.__file__).read_text(),Path(__file__).with_name('host_stage.sh').read_text()]
    import investigate
    stamp=identity([parent.record(),CONTRACT,Path(investigate.__file__).read_text(),hc.seal(name,parent.revision),*versions])
    return Plan(name,parent.revision,'host',after=(parent.name,),base=parent.base,contract=stamp)

def origin(p,registry):
    parent=registry.load(p.after[0])
    if plan(p.name,parent).record()!=p.record():raise Halt('host receipts or code changed')
    return parent

def allocation(spec):
    key=spec.params['case']
    if hc.CASES[key].system=='linux':return ('linux:display',)
    web=[k for k,v in hc.CASES.items() if v.system=='web']
    return ('chromium:live:'+str(web.index(key)%2),)

def trace(lines):
    sel=sorted({i for index,line in enumerate(lines) if re.search(r'require\(|\bassert |raise |^def |await expect|check\(|\bOPFS\b|IndexedDB',line)
                for i in (index-1,index,index+1,index+2) if 0<=i<len(lines)})
    if len(sel)<12:sel=list(range(min(50,len(lines))))
    if len(sel)>108:sel=[sel[round(i*(len(sel)-1)/107)] for i in range(108)]
    return {i+1:lines[i][:140] for i in sel}

class Lane:
    def __init__(self,p,registry):
        parent=origin(p,registry)
        self.ref,_=evidence(parent,registry)
        self.name=p.name
        self.repo=checkout_root(I)/parent.name
        self.files=hc.seal(self.name,p.revision)
        self.stage=I/'logs'/self.name
        self.stage.mkdir(exist_ok=True)
        if git(self.repo,'rev-parse','HEAD')!=p.revision or git(self.repo,'status','--porcelain'):raise Halt('unexpected field source')
        self.context={};self.digests={}
        for path in sorted({row.script for row in hc.CASES.values()}):
            raw=sp.check_output(['git','show',p.revision+':'+path],cwd=self.repo)
            if raw!=(self.repo/path).read_bytes():raise Halt('unverified host driver')
            self.digests[path]=digest(raw)
            self.context[path]=trace(raw.decode().splitlines())
        version=identity([p.contract,self.ref,self.digests])
        actions={'trial':Action(self.run,resources=allocation,children=('evaluate',),timeout=875,version=version),
            'evaluate':Action(self.evaluate,True,children=('challenge',),version=version),
            'challenge':Action(self.evaluate,True,version=version),
            'aggregate':Action(self.aggregate,version=version)}
        self.flow=Flow(registry.db,self.name,p.revision,p.base,actions,max_nodes=3*len(hc.CASES)+1,max_depth=2)
        self.flow.add([Spec(key,'trial',{'case':key},attempts=1,risk=case.risk) for key,case in hc.CASES.items()]+
                      [Spec('summary','aggregate',after=tuple(hc.CASES),attempts=1)])
    def run(self,ctx):
        key=ctx.spec.params['case']
        verify_all(self.files);verify_all(self.ref)
        row=hc.execute(self.name,ctx.revision,self.files,key,ctx.token,self.digests[hc.CASES[key].script])
        # Errors are data for the aggregate. No automatic repeat of a failed user action.
        if row['verdict']!='passed':return Result(row)
        return Result(row,[Spec('evaluate','evaluate',ctx.spec.params,risk=ctx.spec.risk)])
    def evaluate(self,ctx):
        key=ctx.spec.params['case'];test=hc.CASES[key];path=test.script
        src=self.context[path]
        body='\n'.join(f'{i} {line}' for i,line in src.items())
        verify_all(ctx.parent)
        if ctx.spec.role=='evaluate':
            observed=ctx.parent['observed']
            modes=('sufficient','experiment','unproven')
            guidance='只核实一个当前用户路径的断言。指出成功信号和仍可能发生的一项可达错误。已有对应断言选 sufficient，有具体反例选 experiment，仅凭摘录无法判定选 unproven。'
        else:
            observed=ctx.parent['observed']
            modes=('already','add','uncertain')
            guidance='独立核查反例，指出已有断言或复现所需的最小公开操作，前序仅作待反证材料。'+json.dumps(ctx.parent['opinion'],ensure_ascii=False)[:1150]
        prompt=f'''任务 {key} 同一提交在 Linux ARM64 独立临时目录中运行，linux 为真实 X11 软件绘制，web 为正式静态站点 Chromium。仅限对应场景，不能外推至其他平台或宣称验收整项功能。验证统计 {encode(observed)}。{guidance}
仅返回 {{"decision":"{','.join(modes)} 中一个","path":"{path}","line":行号,"quote":"该行原文至少5字符","finding":"可确认事实与局限","check":"条件、用户动作和关键断言"}}，小于220字。
{path}
{body}'''
        raw,receipt=send(ctx,self.repo,prompt,self.name,'review' if ctx.spec.role=='challenge' else 'develop')
        answer=validate(raw,{path:src},modes)
        nexts=[Spec('challenge','challenge',ctx.spec.params,risk=ctx.spec.risk)] if answer['decision']=='experiment' else []
        return Result(dict(case=key,observed=observed,opinion=answer,**receipt),nexts)
    def aggregate(self,ctx):
        if set(ctx.inputs)!=hc.CASES.keys():raise Halt('missing scenario')
        verify_all(ctx.inputs);verify_all(self.files);verify_all(self.ref)
        totals=Counter();failed=[]
        for key,item in ctx.inputs.items():
            if item['case']!=key:raise Halt('unexpected host receipt')
            if item['verdict']!='passed':failed.append(key);continue
            totals.update({k:v for k,v in item['observed'].items() if isinstance(v,int)})
        sealed=self.stage/(ctx.token+'.json')
        with sealed.open('x') as f:f.write(encode(dict(revision=ctx.revision,base=ctx.base,build=self.files,source=self.ref,tests=ctx.inputs)))
        return Result(dict(counts=dict(Counter(x['verdict'] for x in ctx.inputs.values())),failed=sorted(failed),
               skipped=[],verifications=totals['reports'],controls=dict(totals),evidence=proof(sealed),inputs=self.files))
