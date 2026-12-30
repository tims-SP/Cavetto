"""Identify verified controls for independent reviews without rewriting test logs."""
from pathlib import Path
import json,subprocess as sp
from graph import I,Halt
from agents import N,git,digest
from ledger import DB,snapshot
from delivery import verify,verify_all

def labels(name,values):
    """Only explicit, locally checked contrast contracts may label a failure intentional."""
    if name=='intent-q3':
        from intent_lab import inspect,controls
        if len(values)!=1 or inspect(values[0])!=29 or len(controls(values[0]))!=2:
            raise Halt('missing gesture comparisons')
        return ['前段为未改动候选，29 项 Rust 和两套 TS 通过。两个 MUTANT 段仅针对临时副本，分别放宽 ConfirmResources 和 ConfirmFiles 后相反版本的确认在指定测试失败，退出 101。']
    if name=='blur-q1':
        if len(values)!=1:raise Halt('missing capture controls')
        data=json.loads(values[0].read_text())
        prior=json.loads((I/'logs/blur-7231-prior2.json').read_text())
        if (set(data)!={'blur-7231-linux1','blur-7231-web2'} or data.keys()!=prior.keys()
            or any(row['sha256']!=prior[k]['sha256'] or row['measured']!=prior[k]['measured']
                or len(row['controls'])!=4 or row['controls'].keys()!=prior[k]['controls'].keys()
                or set(row['controls'].values())!={'rejected'} for k,row in data.items())):
            raise Halt('capture drift')
        return ['Linux 和 Web Preview 各一个原始样本通过，八个刻意损坏的对照均被拒绝。']
    if name=='reader-q1':
        from reading_recipe import observed,OK
        if len(values)!=3:raise Halt('missing Reader controls')
        normal,shared,reset=values
        if not (OK in normal.read_text() and observed(shared,'north2 end','north2')
                and observed(reset,'south2','south2 end')):raise Halt('Reader control did not reproduce')
        return ['正常组件，跨来源切换通过。','人为修改的副本，故意跨来源串页。预期失败已命中 north2。','人为修改的副本，故意丢弃原页。预期失败已命中 south2 end。']
    if name=='response-q1':
        from response_lab import variants
        if len(values)!=1:raise Halt('missing transport controls')
        variants(values[0].read_text(),True)
        return ['同一日志内 original 为真实实现，运行 1 项通过。truncated 和 mismatch 是分别移除一个检查的临时副本。预期失败分别命中 partial 和 mismatch。']
    if name=='exports-q2':
        from exports_recipe import OK
        if len(values)!=7:raise Halt('missing export controls')
        text=[p.read_text() for p in values]
        linker='No matching export in "packages/ui-kit/solid/base.jsx" for import "Button"'
        if (any(OK not in text[i] for i in (2,5)) or any(linker not in text[i] for i in (3,4))
            or 'duplicate component in registry' not in text[6] or any(OK in text[i] for i in (3,4,6))):
            raise Halt('unexpected export controls')
        return ['构建正式版。','构建调试版。','原始分组，检查通过。','故意注释 Button 的独立副本，命中链接错误。',
                '故意改名 Button 的独立副本，命中链接错误。','保持同名的合法别名，通过。','注册表故意重复组件名，命中断言。']
    raise Halt('unknown control type')

PROFILES={'reader-q1':'controls','response-q1':'linux','exports-q2':'controls','intent-q3':'linux','blur-q1':'captured'}
def classify(revision,logs,db=DB):
    # Never infer an expected negative from a filename or model-provided label.
    wanted={str((I/'logs'/key).relative_to(I)) for key in logs}
    known={}
    with snapshot(db) as c:
        records=list(c.execute("""SELECT r.name,r.revision,j.result FROM flow_run r JOIN flow_node n ON n.run=r.name
           JOIN job j USING(id) WHERE r.state='open' AND j.role='handoff' AND j.state='done' ORDER BY r.created"""))
    for name,base,value in records:
        if name not in PROFILES or not any(p.startswith('logs/'+name+'/') for p in wanted):continue
        hand=json.loads(value)
        commit=hand.get('local')
        if not commit or git(N,'merge-base',commit,revision)!=commit:continue
        doc=json.loads(verify(hand['summary']).read_text())
        if (doc['local_commit'],doc['revision'],doc['merge'])!=(commit,base,False) or git(N,'rev-parse',commit+'^')!=base:
            raise Halt('unverified candidate')
        candidate=verify(doc['results']['candidate']['candidate']).read_bytes()
        if candidate!=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary',base,commit],cwd=N):
            raise Halt('different patch')
        test=doc['results'][PROFILES[name]]
        if test['patch']!=digest(candidate) or test['outcome']['passed'] is not True:raise Halt('unexpected control')
        refs=test['outcome']['evidence']
        if not {r['path'] for r in refs}&wanted:continue
        files=[verify(r) for r in refs]
        notes=labels(name,files)
        if len(files)!=len(notes):raise Halt('incomplete labels')
        for ref,note in zip(refs,notes):
            if ref['path'] not in wanted:continue
            if ref['path'] in known:raise Halt('conflicting classifications')
            known[ref['path']]=dict(local=commit,applies_to_candidate=commit==revision,
                                    summary=note,proof=ref,receipt=hand['summary'])
    return known

def history(revision,logs):
    known=classify(revision,logs)
    lines=[]
    for key in logs:
        p=I/'logs'/key
        item=known.get(str(p.relative_to(I)))
        header='历史或诊断材料，结论须逐项核对。'
        if item:
            target='候选' if item['applies_to_candidate'] else '前序提交，未据此外推到当前版本'
            header=target+' '+item['local']+' '+item['summary']
            body=verify(item['proof']).read_text(errors='replace')
        else:body=p.read_text(errors='replace')
        excerpt=body if len(body)<640 else body[:100]+'\n…\n'+body[-520:]
        lines.append(key+' · '+header+'\n'+excerpt)
    return '\n'.join(lines)
