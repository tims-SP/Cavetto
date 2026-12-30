"""Reduce the operator inbox to public facts, independent of free-form agent messages."""
import re
from collections import defaultdict

LINKS={
 'receipt-q1':'receipt-q2',
 'linuxmanager-7231':'linuxmanager-7231-portal','linuxmanager-7231-portal':'manager-review-7231',
 'blur-q1-verify':'blur-q1-linux',
 'intent-q1':'intent-q2','intent-q2':'intent-q3',
 'audit-7231':'audit-7231-r1',
 'coverage-r2':'field-r4','board-q1':'board-q3','board-q2':'board-q3','store-q1':'store-q2',
 'contrast-r6':'contrast-r6b','audit-r3':'audit-r4','books-q1':'books-q2','books-q2':'books-q3',
 'html-q1':'html-q2','preview-q1':'preview-q2','preview-q2':'preview-q3','exports-q1':'exports-q2',
}
LABEL={'decision':'需裁决','platform':'待补验','review':'待复核','failed':'未通过','blocked':'阻塞',
       'pending':'等前置','retry':'自动恢复','paused':'已暂停','history':'有后续'}
ORDER=list(LABEL)
TOKEN=re.compile(r'[-.A-Za-z0-9_]{1,80}')
def safe(value):
    return isinstance(value,str) and TOKEN.fullmatch(value) and not value.startswith('oc_sk_')

ADMISSION_ACTIONS={
    'capacity':'总并发已满，等待执行租约释放',
    'model_capacity':'模型并发已满，等待模型租约释放',
    'quota':'额度受限，核对额度窗口和恢复时间',
    'provider':'模型通道受限，核对共享退避和恢复探测',
    'dependency':'等待依赖，核对前置任务验收状态',
    'writer':'等待写入资源，核对当前写入占用',
    'cooldown':'处于冷却期，等待下次调度',
    'width':'达到派发宽度，核对本轮派发范围',
    'priority':'等待优先任务，核对队列顺序',
}

def admission_waits(data,group):
    import admission_log
    if group.get('stage')!='active' or not admission_log.selected(data,group):
        return []
    gated=data.get('barriers',{}).get(group['name'])
    waits=defaultdict(list)
    for node in group['nodes']:
        if node.get('state') not in ('ready','waiting'):continue
        reason=('dependency' if gated or node['state']=='waiting' else
                admission_log.current_wait(node,data.get('now')))
        if reason in ADMISSION_ACTIONS:
            waits[reason].append(node['id'].split(':',1)[-1])
    return [(ADMISSION_ACTIONS[reason],waits[reason]) for reason in ADMISSION_ACTIONS if reason in waits]


def inbox(data):
    import admission_log
    result=[]
    groups={g['name']:g for g in data['groups']}
    head=data['revision']
    waiting=defaultdict(list)
    for child,needs in data.get('barriers',{}).items():
        for name,state in needs.items():
            if safe(name) and safe(child):waiting[name].append(child)
    def record(kind,title,text,*,source=None,keys=(),follow=None,label=None):
        name=source['name'] if source else ''
        if name and not safe(name):return
        downstream=sorted(set(waiting.get(name,[])))
        revision=(source.get('outcome',{}).get('commit') or source['revision']) if source else ''
        keys=[k for k in keys if safe(k)]
        row=dict(id=(name or 'station')+'.'+kind,stage=kind,title=title,summary=text,
            label=label or LABEL[kind],batch=name,revision=revision,keys=sorted(set(keys)),
            blocked=downstream,current=revision==head,follow=follow)
        result.append(row)
    if data.get('ordinary'):
        from collections import Counter
        reasons=Counter(admission_log.current_wait(n,data.get('now')) for n in data['ordinary'])
        details=[f'{reasons[r]} 项{text}' for r,text in ADMISSION_ACTIONS.items() if reasons[r]]
        if details:
            record('pending','普通任务池等待调度','。'.join(details)+'。',label='等待调度')
    provider=data.get('provider',{})
    if provider.get('failures'):
        record('retry','模型通道正在退避','仅允许一次恢复探测，本机检查可以继续。')
    if data.get('expired'):
        record('retry','有过期执行租约','下一次领取前检查并收回过期租约。')
    for name,g in groups.items():
        state=g['stage'];out=g.get('outcome',{})
        follow=g.get('supplement') or LINKS.get(name)
        if follow not in groups or not safe(follow):follow=None
        if follow:
            record('history','已有后续批次','原始结论保留。请到后续批次查看独立结果。',source=g,follow=follow)
            continue
        if state=='active' and g['revision']==head:
            waits=admission_waits(data,g)
            if waits:
                keys=[key for _,items in waits for key in items]
                summary='。'.join(f'{len(items)} 项{action}' for action,items in waits)
                record('pending',f'{len(keys)} 项等待调度',summary+'。',source=g,keys=keys,label='等待调度')
        elif state=='review':
            ids=[n['id'].split(':',1)[-1] for n in g['nodes'] if n.get('role')=='audit-part' and n.get('decision')=='repair']
            record('review',f'{len(ids)} 个分片建议复查','在对应提交查证建议。分片意见不能代替复核人裁决。',source=g,keys=ids)
        elif state=='incomplete':
            cases=out.get('skipped',[])
            host='Windows cmd.exe' if 'windows_launcher' in cases else '对应宿主'
            record('platform','需要 '+host,'在相同提交的真实宿主补跑缺失项。已完成的部分仅供研判。',source=g,keys=cases)
        elif state=='failed':
            failed=out.get('failed',[])
            failed_ids={name+':'+key for key in failed if safe(key)}
            held=any(data['barriers'][child][name]=='incomplete' for child in waiting.get(name,()))
            if held and any(n.get('id') in failed_ids and n.get('role')=='measure' and n.get('state')=='done'
                            and n.get('verdict')=='failed' for n in g['nodes']):
                record('failed','测量失败，先查因，复测须另建批次',
                       '用 flow show 核对失败节点。预检不能解锁复核，--retry 不会重测已落账的结果。查明原因后如需复测，另建批次并配对复核。',
                       source=g,keys=failed)
            else:
                record('failed','测试或实验未得到预期结果','核对首败和对照实验，再决定是否需要修复。',source=g,keys=failed)
        elif state=='blocked':
            root=[n['id'].split(':')[-1] for n in g['nodes'] if n.get('state')=='blocked' and not n.get('wait')]
            record('blocked','执行受阻','先检查没有未完成前置的失败节点。',source=g,keys=root)
        elif state=='paused':
            record('paused','批次已暂停','保留执行进度，等待明确恢复。',source=g)
        elif state=='done' and out.get('commit')==head and out.get('pending'):
            record('review','当前交接仍有 '+str(int(out['pending']))+' 项架构待审','需要同版完整检查和独立复核。交接仅发生在本地。',source=g)
        elif state=='done':
            topics=[n['topic'] for n in g['nodes'] if n.get('role')=='assign' and n.get('decision')=='decision' and safe(n.get('topic'))]
            if topics:
                record('decision','建议复核产品决策','只读研判涉及产品取舍。先核对适用版本与产品待办，再决定是否介入。',source=g,keys=topics)
        if name in waiting and not any(r['batch']==name for r in result):
            record('pending','下游等待前置验收','前置工作完成后会按原范围自动解除阻塞。',source=g)
    for name,plan in data.get('unstarted_development',{}).items():
        if name in groups:continue
        prior=plan['revision']!=head
        record('history' if prior else 'pending',
               '旧版实施未开始' if prior else '实施已登记，尚无执行记录',
               '保留原声明，核对当前版本后再派工。' if prior else
               '先核对前台和预检进度。若已中断，使用同版 flow live 点名接续。',
               source=dict(name=name,revision=plan['revision']),keys=plan['topics'],
               label='旧版实施' if prior else '待启动')
    for name,plan in data.get('unstarted_proposals',{}).items():
        if name in groups or not safe(plan['field']):continue
        prior=plan['revision']!=head
        record('history' if prior else 'pending',
               '旧版提案无执行记录' if prior else '提案已登记，尚无执行记录',
               '保留原绑定。对照原版启动日志核查输入文件和字节上限，修正后在新提交预演。' if prior else
               '可能正在准备。先核对前台进度和启动日志。接续时保留原范围和工作树。',
               source=dict(name=name,revision=plan['revision']),keys=[plan['field'],*plan['topics']],
               label='旧版提案' if prior else '待启动')
    declared=admission_log.upstream_revisions(data)
    listed=set(groups).union(data.get('unstarted_development',{}),data.get('unstarted_proposals',{}))
    for source,children in waiting.items():
        if source not in listed:
            revision=declared.get(source)
            if revision:
                prior=revision!=head
                record('history' if prior else 'pending',
                       '旧版未启动的声明' if prior else '已登记，等待上游启动',
                       '保留原始声明，当前版本单独派工。' if prior else '尚无执行记录。',
                       source=dict(name=source,revision=revision),keys=[source],
                       label='旧版声明' if prior else None)
                continue
            result.append(dict(id=source+'.pending',stage='pending',title='已登记，等待上游启动',
                summary='尚无执行记录。',label=LABEL['pending'],batch='',revision='',keys=[source],
                blocked=sorted(set(children)),current=False,follow=None))
    result.sort(key=lambda x:(x['stage']=='history',not x['current'] and bool(x['revision']),
                              ORDER.index(x['stage']),-len(x['blocked']),x['id']))
    return result


def preflight_reviews(data, root):
    """Collapse repeated field preflights for the current HEAD into advisory counts."""
    from collections import Counter
    from types import SimpleNamespace
    from assessment_gate import complete
    from field_suite import architecture_base
    revision = data['revision']
    names = sorted(g['name'] for g in data['groups']
                   if g['revision'] == revision and g.get('base') == data.get('base')
                   and re.fullmatch(r'field-' + re.escape(revision[:10]) + '-[0-9a-f]{12}', g['name']))
    if not names or not data.get('base'):
        return []
    target = SimpleNamespace(revision=revision, base=architecture_base(revision, data['base']))
    seen = set()
    sources = []
    for name in names:
        folder = root / 'plans' / (name + '-field')
        if not complete(folder, target):
            continue
        # Never relay the paths, log text or model output as command-line data.
        entries = {line for line in (folder / 'audit').read_text().splitlines()
                   if re.match(r'^review REVIEW-[A-Z0-9-]{1,48} ', line)}
        if entries:
            sources.append(name)
            seen.update(entries)
    if not seen:
        return []
    counts = Counter(line.split()[1] for line in seen)
    return [dict(id='preflight.review', stage='review', label=LABEL['review'], batch=sources[0],
                 revision=revision, base=target.base, current=True, blocked=[], follow=None,
                 keys=[f'{key}={counts[key]}' for key in sorted(counts)],
                 title=f'同版预检有 {len(seen)} 项架构待审',
                 summary='按原始预检逐项核实。预检和模型意见都不能代替独立裁决。')]
