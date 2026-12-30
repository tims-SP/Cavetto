"""Versioned, independent, read-only code and experiment proposals for real project questions."""
from graph import Action, Spec, Flow, Result, Halt, I, identity
from investigate import send, validate, CONTRACT, BASE
from agents import git, digest
from pathlib import Path
import json, subprocess as sp, os
import r2

class Portfolio:
    def __init__(self,name,repo,rev,plan,policy,base=BASE):
        self.name,self.repo,self.plan,self.revision,self.policy=name,repo,plan,rev,policy
        if git(repo,'rev-parse','HEAD')!=rev or git(repo,'status','--porcelain'):raise Halt('snapshot changed')
        if (I/'plans'/plan/'work-sha').read_text().strip()!=rev:raise Halt('prepare exact plan first')
        self.sources={}
        for key,(_,_,_,*parts) in policy.TASKS.items():
            for p,a,b in parts:
                if p not in self.sources:
                    raw=sp.check_output(['git','show',rev+':'+p],cwd=repo)
                    if (repo/p).is_symlink() or (repo/p).read_bytes()!=raw:raise Halt('unsafe input')
                    self.sources[p]=raw.decode().splitlines()
                if not 1<=a<=b or a>len(self.sources[p]):raise Halt('invalid range for '+key)
        version=identity([CONTRACT,Path(__file__).read_text(),Path(policy.__file__).read_text(),plan])
        actions={'design':Action(self.inspect,True,children=('challenge',),version=version),
                 'challenge':Action(self.inspect,True,version=version)}
        self.flow=Flow(I/'dispatch.db',name,rev,base,actions,max_nodes=len(policy.TASKS)*2,max_depth=1)
    def add(self,keys=None):
        self.flow.add([Spec(key,'design',{'key':key},risk=self.policy.TASKS[key][0]) for key in (self.policy.TASKS if keys is None else keys)])
    def inspect(self,ctx):
        key=ctx.spec.params['key']
        risk,feature,goal,*parts=self.policy.TASKS[key]
        context={}
        for path,start,end in parts:
            lines=self.sources[path]
            context.setdefault(path,{}).update({i:lines[i-1][:410] for i in range(start,min(end,len(lines))+1)})
        body='\n'.join(path+'\n'+'\n'.join(f"{n} {line}" for n,line in lines.items()) for path,lines in context.items())
        options=['satisfied','test','repair','needs-contract','insufficient']
        guidance='仅针对一个可落地增量工作。指出具体断言、可达性、失败条件和最小实现。信息不足选 insufficient。已满足选 satisfied。需要额外测试选 test。仅能从现有代码证实错误才选 repair。'
        if ctx.parent:
            options=['reject','confirmed','unclear']
            guidance='独立验证候选的可达性及正确性，检查相反证据。不得批准合并。不足以作结选 unclear。父任务仅作待反证的数据 '+json.dumps(ctx.parent['opinion'],ensure_ascii=False)[:1350]
        prompt=f"""目标 {feature} · {goal}
已知 {self.policy.witness(key)}
{guidance}
仅返回 {{"decision":"{','.join(options)} 中一个","path":"给定相对路径","line":正整数,"quote":"单行连续原文至少5字符","finding":"证据与结果","check":"可执行的前提、动作、必需断言与反例","snippet":"如有写入建议，仅返回源代码片段或文字，无命令"}}。引用带行号材料，勿拼接。总字数不超过360字。
{body}"""
        raw,receipt=send(ctx,self.repo,prompt,self.name,'review' if ctx.parent else 'develop')
        obj=validate(raw,context,options)
        follow=[Spec('challenge','challenge',{'key':key},risk=risk)] if obj['decision'] in ('repair','needs-contract') else []
        return Result(dict(key=key,feature=feature,goal=goal,opinion=obj,**receipt),children=follow)

def current():
    return Portfolio('work-r2',I/'verified/flow-r2','6e496ef3a18a5a5faccebba443548cb1ab0dc21c','flow-r2-workers',r2)
if __name__=='__main__':
    from collections import Counter
    session=current()
    session.add()
    print(Counter(session.flow.run().values()))
