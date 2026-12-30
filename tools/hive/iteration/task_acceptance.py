"""Claim only outstanding catalog entries and derive operator scenarios for the local workbench."""
from agents import *
from ready import Pool, Job
label='acceptance20'
sha=git(N,'rev-parse','HEAD')
catalog='docs/product/catalog.json'
payload=(N/catalog).read_bytes()
rows=json.loads(payload)['delivery']['tasks']
open_rows=[t for t in rows if t['status']!='已验证']
i={r['id']:r for r in rows}
assert len(open_rows)==len(set(r['id'] for r in open_rows))
subprocess.run([I/'prep',label+'-worker',catalog],cwd=N,check=True)
assert sha==git(N,'rev-parse','HEAD') and (N/catalog).read_bytes()==payload
def make(r):
    key=label+'-'+r['id'].lower()
    goal="""根据项目现行条目写一个可由人重现的验收用例，供本地开发工作台使用。仅覆盖材料可证范围；不声称已测或通过；不杜撰命令、按钮或机型。以真实使用者的一条动作路径出发，提取需要先打通的底层机制，失败后的可观察结果，重进或恢复的动作，验收应保留的证据。限制只写原条目的约束。未裁决的提案写验证设计而非新增承诺。严格只返回 JSON 字符串字段 {"entry":"从哪里开始","use":"做什么、期望看到什么","base":"底层先决条件","failure":"一次独立失败注入及恢复操作","evidence":"如何判定","boundary":"本地验证不能替代什么"}。每项 10 到 86 个中文字符。"""
    raw={**r,'evidence':[str(e)[:450] for e in r['evidence'][-2:]]}
    raw['dependencies']=[str(k)+' '+i.get(k,{}).get('title','') for k in r['dependencies']]
    body=json.dumps(raw,ensure_ascii=False)
    def run(attempt):
        outname=key+'-'+str(attempt)
        value=task(outname,'test',goal,body,repo=N,sha=sha)
        if not isinstance(value,dict) or sorted(value)!=sorted(['entry','use','base','failure','evidence','boundary']) or any(type(v)!=str or not 2<=len(v)<=230 for v in value.values()):
            raise Invalid('invalid test case format')
        return dict(source=outname+'.json',sha=sha,task=r['id'],catalog_sha256=digest(payload))
    priority={'P0':3,'P1':2,'P2':1}.get(r['priority'],0)
    return Job(key,'test',run,remote=True,priority=priority,version=digest((sha+goal+body).encode()))
jobs=[make(t) for t in open_rows]
print('tasks',len(jobs),'budget',CONCURRENCY,flush=True)
results=Pool(I/'dispatch.db',jobs).run()
save(I/'logs'/(label+'-status.json'),dict(base=B,commit=sha,limit=CONCURRENCY,results=results))
print('completed',sum(v=='done' for v in results.values()),'of',len(jobs))
if any(v!='done' for v in results.values()):sys.exit(1)
