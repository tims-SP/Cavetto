"""Trace assertions to actual local journeys. No customer data, screenshots or raw logs in prompts."""
import json
import os
import re
import subprocess as sp
from pathlib import Path
from graph import Action, Flow, Spec, Result, Halt, I, identity
from agents import git, digest
from investigate import BASE,REV,REPO,send,validate,CONTRACT

LINUX="save-receipt activity-recovery connections board-references board-restore board-recovery reader-progress files-retry books-reading books-excerpt-retry books-removal foundation-retrieve home-reset reading workspace".split()
WEB="article-receipt save-recovery board-recovery reader-progress reader-error-feedback books-recovery books-epub-site image-copy board-pages-IndexedDB board-pages-OPFS".split()
CASES={platform+'-'+case:(platform,case) for platform,names in [('linux',LINUX),('web',WEB)] for case in names}

def source(key):
    platform,case=CASES[key]
    return 'tools/e2e/run-'+platform+'-'+case.split('-IndexedDB')[0].split('-OPFS')[0]+'.py'

def files(key):
    platform,case=CASES[key]
    if platform=='linux':
        root=I/'flow-real'/case
        log=I/'logs/flow-real'/(case+'.log')
        if (case+' 0') not in (I/'logs/flow-real/status').read_text().splitlines() or log.read_text().splitlines()[0]!=REV:
            raise Halt('unauthenticated Linux log')
    else:
        root=I/('flow-case-'+case)
        log=I/'logs'/('flow-case-'+case+'.log')
        if (I/'logs/flow-site.source').read_text().strip()!=REV:
            raise Halt('site mismatch')
    expected=6 if case=='article-receipt' else 2 if platform=='web' and case in ('save-recovery','board-recovery','books-recovery','books-epub-site','image-copy') else 1
    paths=sorted(root.rglob('result.json' if case=='home-reset' else 'report.json'))
    if len(paths)!=expected:raise Halt('unexpected report count for '+key)
    for p in paths:
        data=json.loads(p.read_text())
        if not data or data.get('passed') is False or data.get('failures') or data.get('errors'):raise Halt('report requires investigation')
    return {str(f.relative_to(I)):digest(f.read_bytes()) for f in [log,*paths]}

def context(key):
    path=source(key)
    lines=sp.check_output(['git','show',REV+':'+path],cwd=REPO).decode().splitlines()
    select={n for i,s in enumerate(lines) if re.search(r'require\(|\bassert |raise |^def |await expect|check\(|\bOPFS\b|IndexedDB',s)
            for n in (i-1,i,i+1,i+2) if 0<=n<len(lines)}
    if len(select)<12:select.update(range(min(45,len(lines))))
    ordered=sorted(select)
    if len(ordered)>115:ordered=[ordered[round(i*(len(ordered)-1)/114)] for i in range(115)]
    src={i+1:lines[i][:164] for i in ordered}
    return {path:src},path+'\n'+'\n'.join(str(n)+' '+s for n,s in src.items())

def inspect(ctx):
    key=ctx.spec.params['key']
    evidence=files(key)
    src,body=context(key)
    topic={'web-board-pages-OPFS':'OPFS 中删除再导出一致性，文件系统路径和重载',
           'web-board-pages-IndexedDB':'IndexedDB 的分页与全局查询一致性、无关行披露'}.get(key,'用户操作后的持久化结果、重启可见性与负面路径')
    decision=('sufficient','experiment','unproven') if not ctx.parent else ('already','add','uncertain')
    goal='检查具体业务是否可能在断言通过时仍有错误。只在可精确指出缺失的断言和反例时选 experiment，已有局部覆盖选 sufficient，材料不够选 unproven。'
    if ctx.parent:
        goal='反证前一项结论。若成立选 add 并写出复用本脚本已有 API 的最小独立测试片段。已覆盖选 already，缺材料选 uncertain。候选意见仅作数据 '+json.dumps(ctx.parent['opinion'],ensure_ascii=False)[:1350]
    prompt=f"""限定旅程 {key}，聚焦 {topic}。本地实跑产生 {len(evidence)-1} 份报告，仅作本轮范围的证据。以下是脚本中筛选的执行和验收行，行号为一基制。禁止推测其他平台，不扩大产品范围。
{goal}
只返回 {{"decision":"取值为 {','.join(decision)} 之一","path":"所给文件全路径（相对仓库）","line":正整数,"quote":"精确复制单行连续至少五个字符","finding":"明确可核验的用户结果及范围","check":"初始条件、动作、期望和反例","snippet":"如有则给最小测试增量，无命令"}}，正文不超300字。
{body}"""
    ans,receipt=send(ctx,REPO,prompt,'journeys','review' if ctx.parent else 'develop')
    obj=validate(ans,src,decision)
    follow=[Spec('verify','verify',{'key':key},risk=ctx.spec.risk)] if obj['decision']=='experiment' else []
    return Result(dict(key=key,opinion=obj,proof=evidence,**receipt),children=follow)

def start(name='journeys-v2'):
    if git(REPO,'rev-parse','HEAD')!=REV or git(REPO,'status','--porcelain'):raise Halt("snapshot changed")
    sp.run([I/'prep',name+'-worker',*sorted(set(source(k) for k in CASES))],env=dict(os.environ,N=str(REPO)),cwd=REPO,check=True)
    stamp=identity([CONTRACT,Path(__file__).read_text(),{key:files(key) for key in CASES}])
    p=Flow(I/'dispatch.db',name,REV,BASE,{'journey':Action(inspect,True,children=('verify',),version=stamp),'verify':Action(inspect,True,version=stamp)},max_nodes=2*len(CASES),max_depth=1)
    p.add([Spec(k.lower(),'journey',{'key':k},risk=5 if re.search(r'receipt|save|recovery',k) else 3) for k in CASES])
    return p

if __name__=='__main__':
    print(start().run())
