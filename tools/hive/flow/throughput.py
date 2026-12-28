"""Count work recorded for one revision. Never inspect provider logs or change the queue."""
from collections import Counter, defaultdict
import json
import re
import time

from agents import N, git
from graph import Halt
from ledger import LIMIT, LEASE_ROLES, lease_activity, lease_history, lease_state, snapshot, valid_time

STATES = dict(ready='待领', running='运行', expired='过期', unconfirmed='期限不明',
              waiting='等待', blocked='阻塞', stale='废弃', done='完成', unknown='未知')
INDEPENDENT = ('review', 'refute', 'challenge')


class Revision:
    """Scope both shared lease queries to exactly the same nodes, keeping event order."""
    def __init__(self, connection, revision):
        self.connection = connection
        self.revision = revision

    def execute(self, query):
        return self.connection.execute("""
            WITH selected AS (SELECT n.id FROM flow_node n JOIN flow_run r ON n.run=r.name
                              WHERE r.revision=?),
                 job AS (SELECT j.* FROM main.job j JOIN selected USING(id)),
                 event AS (SELECT e.rowid AS rowid,e.* FROM main.event e JOIN selected USING(id))
            """ + query, (self.revision,))


def field(rows):
    """Reconcile Field.total with final observations. Linux can replace one local skip."""
    counts = Counter()
    checks = recovered = 0
    cases = {}
    for role, result in rows:
        if role not in ('measure', 'linux'):
            continue
        key = result['case']
        if not isinstance(key, str) or not key:
            return None
        if role == 'linux':
            old = cases[key]
            if (old['verdict'] != 'skipped' or old['platform'] != 'local'
                    or (old['task'], old['path']) != (result['task'], result['path'])):
                return None
        elif key in cases:
            return None
        if result['platform'] != ('linux' if role == 'linux' else 'local'):
            return None
        verdict, tests, skips, code = (result[k] for k in ('verdict', 'tests', 'skips', 'exit'))
        if any(type(n) is not int for n in (tests, skips, code)) or not 0 <= skips <= tests:
            return None
        if verdict not in ('passed', 'skipped', 'failed'):
            return None
        if verdict != 'failed' and (code or not tests or (skips > 0) != (verdict == 'skipped')):
            return None
        cases[key] = result
    for result in cases.values():
        verdict = result['verdict']
        if verdict != 'failed':
            checks += result['tests'] - result['skips']
        counts[verdict] += 1
        recovered += result['platform'] == 'linux' and verdict == 'passed'
    summary, = (result for role, result in rows if role == 'aggregate')
    if (counts != summary['counts'] or any(type(v) is not int for v in summary['counts'].values())
            or type(summary['verifications']) is not int or checks != summary['verifications']
            or type(summary['recovered']) is not int or recovered != summary['recovered']):
        return None
    for verdict in ('failed', 'skipped'):
        expected = sorted(k for k, v in cases.items() if v['verdict'] == verdict)
        if not isinstance(summary[verdict], list) or sorted(summary[verdict]) != expected:
            return None
    return counts, checks


def report(db, revision=None):
    if revision is None:
        revision = git(N, 'rev-parse', 'HEAD')
    if not re.fullmatch('[0-9a-f]{40}', revision):
        raise Halt('请使用完整的 40 位小写提交号')
    states = Counter()
    opinions = dict.fromkeys(('develop', 'assess', 'assign', *INDEPENDENT), 0)
    checks = dict(counts=dict(passed=0, skipped=0, failed=0), scenarios=0, checks=0,
                  groups=0, invalid_groups=0, scenarios_per_minute=None)
    leases = dict(active=0, active_by_role=dict.fromkeys((*LEASE_ROLES, 'other'), 0),
                  expired=0, peak=0, shared_limit=LIMIT)
    events = dict(count=0, seconds=None)
    data = dict(revision=revision, queue='missing', groups=0, nodes=0, counts=states,
                attempts=0, retries=0, events=events, leases=leases, regression=checks,
                opinions=dict(total=0, independent=0, by_role=opinions))
    if not db.is_file():
        return data
    groups, unfinished = defaultdict(list), set()
    with snapshot(db, detached=True) as conn:
        data['queue'] = 'empty'
        if not conn.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone():
            return data
        scope = Revision(conn, revision)
        now = time.time()
        for run, role, state, attempt, until, raw in scope.execute("""
                SELECT n.run,j.role,j.state,j.attempt,j.until_time,j.result FROM job j
                JOIN flow_node n USING(id) ORDER BY n.rowid"""):
            if state == 'running':
                state = lease_state(until, now)
            states[state if state in STATES else 'unknown'] += 1
            if state != 'done':
                unfinished.add(run)
            data['attempts'] += attempt
            data['retries'] += max(0, attempt - 1)
            try:
                result = json.loads(raw) if state == 'done' and raw else {}
            except (ValueError, RecursionError):
                result = {}
            if not isinstance(result, dict):
                result = {}
            groups[run].append((role, result))
            opinion = result.get('opinion')
            decision = opinion.get('decision') if isinstance(opinion, dict) else None
            if role in opinions and isinstance(decision, str) and decision.strip():
                opinions[role] += 1
        if not groups:
            return data
        roles, _, expired = lease_activity(scope, now)
        leases.update(active=sum(roles.values()), active_by_role=roles, expired=expired,
                      peak=lease_history(scope)[0])
        count, start, end = scope.execute('SELECT count(*), min(at), max(at) FROM event').fetchone()
        events['count'] = count
        if valid_time(start) and valid_time(end) and valid_time(end-start):
            events['seconds'] = end-start

    data.update(queue='observed', groups=len(groups), nodes=sum(states.values()))
    data['opinions'].update(total=sum(opinions.values()), independent=sum(opinions[k] for k in INDEPENDENT))
    for run, rows in groups.items():
        if run in unfinished or not {'measure', 'aggregate'} <= {role for role, _ in rows}:
            continue
        # A manager replay has measure and aggregate nodes but no field cases.
        if not any(role == 'measure' and 'case' in result or role == 'aggregate' and 'recovered' in result
                   for role, result in rows):
            continue
        try:
            verified = field(rows)
        except (ValueError, TypeError, KeyError):
            verified = None
        if verified is None:
            checks['invalid_groups'] += 1
            continue
        counts, verifications = verified
        checks['groups'] += 1
        checks['checks'] += verifications
        checks['scenarios'] += sum(counts.values())
        for key, value in counts.items():
            checks['counts'][key] += value
    if events['seconds'] and not unfinished and checks['scenarios'] and not checks['invalid_groups']:
        rate = checks['scenarios'] * 60 / events['seconds']
        if valid_time(rate):
            checks['scenarios_per_minute'] = round(rate, 2)
    return data


def render(data):
    lines = ['提交 ' + data['revision']]
    if not data['nodes']:
        return '\n'.join(lines + ['本机队列不存在' if data['queue'] == 'missing' else '该提交暂无节点记录'])
    leases, window, field, advice = (data[k] for k in ('leases', 'events', 'regression', 'opinions'))
    roles, counts, by_role = leases['active_by_role'], field['counts'], advice['by_role']
    states = ' '.join(f"{label} {data['counts'][s]}" for s, label in STATES.items() if data['counts'].get(s))
    span = '未知' if window['seconds'] is None else f"{window['seconds']:.2f} 秒"
    rate = field['scenarios_per_minute']
    lines.extend([
        f"{data['groups']} 组 · {data['nodes']} 个节点 · {states}",
        f"尝试 {data['attempts']} 次，含重试 {data['retries']} 次 · {window['count']} 个事件，跨度 {span}",
        f"同版租约峰值 {leases['peak']}，当前 {leases['active']}，全局共享上限 {leases['shared_limit']}",
        f"开发 {roles['development']} 验证 {roles['verification']} 复核 {roles['review']} 其他 {roles['other']}",
        f"回归 {field['scenarios']} 场景 · 通过 {counts['passed']} 跳过 {counts['skipped']} 失败 {counts['failed']}"
        f" · 核对 {field['checks']} 项 · 汇总不符 {field['invalid_groups']} 组",
        f"同版事件跨度内每分钟 {rate} 个场景，含跳过与失败" if rate is not None else "样本不足或尚未完成，暂不折算每分钟场景数",
        f"意见 {advice['total']} 条 · 开发 {by_role['develop']} 研判 {by_role['assess']} 拆分 {by_role['assign']}"
        f" 独立复核与反证 {advice['independent']}",
        "节点完成、回归结果和意见均不代表产品验收通过。",
    ])
    return '\n'.join(lines)
