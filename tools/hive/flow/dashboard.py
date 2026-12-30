"""Offline operator view. Embed public queue fields, never raw answers, logs or lease tokens."""
from pathlib import Path
from collections import Counter
import json,os,tempfile,sys
from graph import I,encode
from ledger import LEASE_ROLES,lease_state,report,proof_listing
from workshop import exclusive

from decisions import LINKS,inbox
import admission_log
TITLES={
 'pair-v1':'保存路径的边界与反例','admit-v1':'签名挂载与保存确认','journeys-v2':'桌面与浏览器实测',
 'work-r2':'故障定位与验证方案','checks-r2':'应用与运行时测试','coverage-r2':'首轮测试覆盖',
 'resize-q1':'反向焦点导航','work-r3':'授权、重试与挂载','board-q1':'看板阅读回归 · 首次构建',
 'board-q2':'看板阅读回归 · 第二次构建','board-q3':'撤回保存权限后继续阅读',
 'store-q1':'条件写入 · 首次构建','store-q2':'并发条件写入','work-r4':'桌面确认与订阅状态',
 'field-r4':'跨平台验收与补测','audit-r3':'全量差异审查','audit-r4':'全量差异审查',
 'redux-q1':'Redux 原生调试与重放','work-r5':'安装目录与修复','work-r6':'应用边界的验收方案',
 'contrast-r6':'首轮隔离对照','contrast-r6b':'应用对照实验','x11-r7':'桌面、构建与 SDK',
 'feed-q1':'Reader 表头分隔','work-r7':'争议复核与测试设计',
 'work-r8':'启动、包与安装目录','work-r9':'设置页及日历诊断','work-r10':'文章解析与安装目录复核',
 'settings-q1':'设置页主题与日历可见性','html-q1':'标记文本与段落边界','html-q1-verify':'Reader 与保存流程回归',
 'feed-lab-f701':'真实解析器对照','audit-save-remote':'分离测试分支复核','audit-da38':'设置页候选全量复核',
 'toolkit-da38':'控件与选择行为','toolkit-linux-da38':'Linux 补验与同版全量复测',
 'ui-da38':'界面与交互','workspace-da38':'工作区、安装与恢复','launch-da38':'启动、打包与 Worker',
}
def ordinary_summary(data):
    """Count retained ordinary jobs once. Only publish numbers, never row identifiers."""
    rows = data.get('ordinary')
    if data.get('selected_run') or not isinstance(rows, list):
        return None
    now = data['now']
    counts = dict.fromkeys(('done', 'waiting', 'running', 'blocked', 'expired', 'unconfirmed', 'other'), 0)
    latest = None
    recent = 0
    for row in rows:
        state = row.get('state')
        if state == 'running':
            state = lease_state(row.get('until_time'), now)
        elif state == 'ready':
            state = 'waiting'
        counts[state if type(state) is str and state in counts else 'other'] += 1
        # Sampling started after the pool. Prior jobs need no invented timestamps.
        history = row.get('admission_history')
        if not isinstance(history, list) or not history:
            history = [row.get('admission')]
        claimed = max((v['at'] for raw in history if (v := admission_log.public(raw))
                       and v['reason'] == 'claimed' and v['at'] <= now), default=None)
        if claimed is not None:
            latest = max(latest or 0, claimed)
            recent += int(now - claimed <= 3600)
    return dict(total=len(rows), **counts, last_claim=latest,
                claimed_hour=recent if latest is not None else None)


def public(data):
    selected={k:data[k] for k in ('now','base','revision','limit','active','expired','catalog')}
    base,maximum=data.get('base_limit'),data.get('adaptive_max')
    if type(base) is int and base>=1 and (maximum=='auto' or type(maximum) is int and maximum>=base):
        selected.update(base_limit=base,adaptive_max=maximum)
    counts=data.get('active_by_role')
    if isinstance(counts,dict) and type(data['active']) is int:
        values={k:counts.get(k) for k in (*LEASE_ROLES,'other')}
        if all(type(n) is int and n>=0 for n in values.values()) and sum(values.values())==data['active']:
            selected['active_by_role']=values
    selected['lease_peak']=data.get('lease_peak')
    selected['inbox']=inbox(data)
    selected['dispatch']=admission_log.summary(data)
    selected['ordinary_summary']=ordinary_summary(data)
    selected['provider']={k:v for k,v in data['provider'].items() if k in ('name','model','leases','cause','until','probing','failures')}
    for source,target in ((data,selected),(data['provider'],selected['provider'])):
        target['timing']={k:v for k,v in (source.get('timing') or {}).items()
                          if k in ('calls','peak','slots','p50','p95','window_seconds',
                                   'busy_seconds','mean_active','peak_seconds',
                                   'idle_seconds','longest_gap_seconds','busy_percent')}
    selected['groups']=[]
    by_name={g['name']:g for g in data['groups']}
    total=Counter()
    visible=proof_listing()
    for g in data['groups']:
        row={k:g[k] for k in ('name','revision','base','stage','review_changes','outcome','created')}
        row['lease_peak']=g.get('lease_peak')
        row['title']=TITLES.get(g['name'],g['name'])
        next_run=g.get('supplement') or LINKS.get(g['name'])
        row['follow']=next_run if next_run in by_name else None
        row['nodes']=[]
        for item in g['nodes']:
            brief={k:item.get(k) for k in ('id','role','state','risk','parent','attempt','attempts','unlocks','path','wait','after','requires','topic','goal','scope','platform','decision','tests','verdict','pending','commit','resources')}
            brief['proofs']=[v for v in item['proofs'] if visible(v)]
            if sample:=admission_log.public(item.get('admission')):
                brief['admission']=sample
                history=item.get('admission_history')
                if isinstance(history,list):
                    brief['admission_history']=[s for v in history if (s:=admission_log.public(v))]
            if item['state']=='running':
                brief['state']=lease_state(item.get('until_time'),data['now'])
            if item['state']=='blocked':
                brief['reason']='前置任务未验收' if item['wait'] else '查看本地首败记录'
            row['nodes'].append(brief)
        row['counts']=dict(Counter(n['state'] for n in row['nodes']))
        total.update(row['counts'])
        selected['groups'].append(row)
    selected['counts']=dict(total)
    return selected

def page(data):
    value=encode(public(data)).replace('&',r'\u0026').replace('<',r'\u003c').replace('>',r'\u003e').replace('\u2028',r'\u2028').replace('\u2029',r'\u2029')
    template=Path(__file__).with_name('board-template.html').read_text()
    if template.count('@@SNAPSHOT@@')!=1:raise ValueError('invalid template')
    app=Path(__file__).with_name('board.js').read_text()
    return template.replace('<!-- APP -->','<script>'+app+'</script>').replace('@@SNAPSHOT@@',value)

def export(data=None,path=None):
    dest=Path(path) if path else I.parent/'flow-board.html'
    with exclusive('render-local-board'):
        snapshot=page(report() if data is None else data)
        # Workers check Git status while the board refreshes. Keep both names
        # under the existing generated-board rule, including during fsync.
        pending = tempfile.NamedTemporaryFile(mode='w', encoding='utf-8', dir=dest.parent,
                                              prefix='.flow-view-', suffix='-board.html', delete=False)
        try:
            with pending:
                pending.write(snapshot)
                pending.flush()
                os.fsync(pending.fileno())
            os.replace(pending.name, dest)
        finally:
            Path(pending.name).unlink(missing_ok=True)
    return dest

if __name__=='__main__':print(export())
