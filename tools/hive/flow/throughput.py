"""Count work recorded for one revision. Read only the queue and local call receipts."""
from collections import Counter, defaultdict
import json
import re
import sqlite3
import time

from agents import N, git
from capacity import ADAPTIVE_MAX
from graph import Halt, identity, label
from ledger import (LIMIT, LEASE_ROLES, call_stats, duration_stats, lease_activity, lease_history, lease_state,
                    recorded_calls, snapshot, valid_time)

STATES = dict(ready='待领', running='运行', expired='过期', unconfirmed='期限不明',
              waiting='等待', blocked='阻塞', stale='废弃', done='完成', unknown='未知')
INDEPENDENT = ('review', 'refute', 'challenge')
UNKNOWN = '批次不存在或不属于指定提交'


class Revision:
    """Scope both shared lease queries to exactly the same nodes, keeping event order."""
    def __init__(self, connection, revision, runs=()):
        self.connection = connection
        self.where = 'r.revision=?'
        self.params = (revision,)
        if runs:
            self.where += ' AND r.name IN (SELECT value FROM json_each(?))'
            self.params += (json.dumps(runs),)
            count, = connection.execute('SELECT count(*) FROM flow_run r WHERE ' + self.where,
                                        self.params).fetchone()
            if count != len(runs):
                raise Halt(UNKNOWN)

    def execute(self, query):
        return self.connection.execute(f"""
            WITH selected AS (SELECT n.id FROM flow_node n JOIN flow_run r ON n.run=r.name
                              WHERE {self.where}),
                 job AS (SELECT j.* FROM main.job j JOIN selected USING(id)),
                 event AS (SELECT e.rowid AS rowid,e.id,e.state,e.attempt,e.at
                           FROM main.event e JOIN selected USING(id))
            """ + query, self.params)


class LeaseWindow:
    """Integrate the recorded holder count, without reconstructing deadlines."""
    def __init__(self):
        self.start = self.first = self.last = None
        self.count = 0
        self.gaps = self.area = 0
        self.model_area = self.other_area = self.model_peak = self.other_peak = 0
        self.first_model = None
        self.model_seconds = self.parallel = self.mixed = self.at_limit = self.above = 0
        self.last_claim = None
        self.limit_before_last_claim = self.single_tail = 0
        self.classified = True
        self.ordered = True
        self.attempts = {}
        self.holders = set()

    def observe(self, key, attempt, state, at, held, models=None):
        if not self.count:
            self.start = at
        self.count += 1
        if not valid_time(at) or (self.last is not None and at < self.last):
            self.ordered = False
            return
        if self.first is not None:
            elapsed = at - self.last
            self.area += elapsed * held
            if models is None:
                self.classified = False
            else:
                self.model_area += elapsed * models
                self.other_area += elapsed * (held - models)
                self.model_peak = max(self.model_peak, models)
                self.other_peak = max(self.other_peak, held - models)
                # Count each interval once, even if many leases overlap.
                if models:
                    if self.first_model is None:
                        self.first_model = self.last
                    self.model_seconds += elapsed
                    if models > 1:
                        self.parallel += elapsed
                    if held > models:
                        self.mixed += elapsed
                    if models >= LIMIT:
                        self.at_limit += elapsed
                    if models > LIMIT:
                        self.above += elapsed
            if not held:
                self.gaps += elapsed
            elif held == 1:
                self.single_tail += elapsed
        if state == 'running' and type(attempt) is int and attempt > 0:
            if self.first is None:
                self.first = at
            # The preceding interval ends at this claim. Ignore repeated
            # running records while held, but count a re-claim after release.
            if key not in self.holders or self.attempts[key] != attempt:
                self.last_claim = at
                self.single_tail = 0
                self.limit_before_last_claim = self.at_limit
                self.holders.add(key)
            self.attempts[key] = attempt
        elif key in self.attempts and self.attempts[key] == attempt:
            # A split releases its lease while waiting for children. The
            # matching done event can arrive later without a fresh claim.
            self.holders.discard(key)
            if state == 'done':
                self.attempts[key] = None
        self.last = at

    def result(self, nodes):
        if not self.ordered or self.first is None or self.last <= self.first:
            return None
        if len(self.attempts) != nodes or any(n is not None for n in self.attempts.values()):
            return None
        seconds = self.last - self.first
        values = dict(seconds=seconds, gap_seconds=self.gaps, mean_active=self.area / seconds,
                      nodes_per_minute=nodes * 60 / seconds)
        if all(map(valid_time, values.values())):
            return {k: round(v, 2) for k, v in values.items()}

    def by_kind(self):
        if not self.classified:
            return None
        seconds = self.last - self.first
        return dict(model=dict(peak=self.model_peak, mean_active=round(self.model_area / seconds, 2)),
                    non_model=dict(peak=self.other_peak, mean_active=round(self.other_area / seconds, 2)))

    def dispatch_time(self):
        """Split the complete window at its last claim, without inferring readiness."""
        return dict(first_to_last_claim_seconds=round(self.last_claim - self.first, 2),
                    after_last_claim_seconds=round(self.last - self.last_claim, 2),
                    single_lease_tail_seconds=round(self.single_tail, 2),
                    model_at_limit_before_last_claim_seconds=(
                        round(self.limit_before_last_claim, 2) if self.classified else None))

    def model_time(self):
        if not self.classified:
            return None
        delay = None if self.first_model is None else round(self.first_model - self.first, 2)
        return dict(first_delay_seconds=delay, active_seconds=round(self.model_seconds, 2),
                    parallel_seconds=round(self.parallel, 2), mixed_seconds=round(self.mixed, 2),
                    at_limit_seconds=round(self.at_limit, 2))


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


def single_development(conn, revision, groups):
    # A proposals batch can also contain only develop nodes before its reviews start.
    from station import Registry
    name, rows = next(iter(groups.items()))
    if any(role != 'develop' for role, _ in rows):
        return False
    try:
        plan = Registry.registered(conn, name)
    except (sqlite3.Error, ValueError, TypeError, RecursionError):
        return False  # Missing or invalid registration must not affect existing totals.
    return plan.mode == 'develop' and plan.revision == revision


def duration_summary(timings):
    stats = duration_stats(duration for _, duration in timings)
    return dict(count=len(timings), p50_seconds=stats['p50'],
                p95_seconds=stats['p95'], longest_seconds=stats['longest'])


def report(db, revision=None, *, runs=()):
    if revision is None:
        revision = git(N, 'rev-parse', 'HEAD')
    if not re.fullmatch('[0-9a-f]{40}', revision):
        raise Halt('请使用完整的 40 位小写提交号')
    runs = tuple(dict.fromkeys(label(name) for name in runs))
    states = Counter()
    opinions = dict.fromkeys(('develop', 'assess', 'assign', *INDEPENDENT), 0)
    checks = dict(counts=dict(passed=0, skipped=0, failed=0), scenarios=0, checks=0,
                  groups=0, invalid_groups=0, scenarios_per_minute=None)
    leases = dict(active=0, active_by_role=dict.fromkeys((*LEASE_ROLES, 'other'), 0),
                  active_by_kind=dict(model=0, non_model=0), expired=0, peak=0, shared_limit=LIMIT, adaptive_max=ADAPTIVE_MAX, above_base_seconds=None,
                  observed=None, observed_by_kind=None, model_time=None, dispatch_time=None)
    events = dict(count=0, seconds=None)
    data = dict(revision=revision, queue='missing', groups=0, nodes=0, counts=states,
                attempts=0, retries=0, events=events, leases=leases, regression=checks,
                opinions=dict(total=0, independent=0, by_role=opinions),
                codex_tokens=call_stats(())['codex_tokens'], codex_calls=None)
    if not db.is_file():
        if runs:
            raise Halt(UNKNOWN)
        return data
    groups, unfinished = defaultdict(list), set()
    with snapshot(db, detached=True) as conn:
        data['queue'] = 'empty'
        tables = {name for name, in conn.execute("""SELECT name FROM sqlite_master WHERE type='table'
                                                    AND name IN ('flow_run','flow_lease_kind','flow_plan')""")}
        if 'flow_run' not in tables:
            if runs:
                raise Halt(UNKNOWN)
            return data
        scope = Revision(conn, revision, runs)
        if runs:
            data['selected_groups'] = len(runs)
        now = time.time()
        for run, role, state, attempt, until, raw, decided in scope.execute("""
                SELECT n.run,j.role,j.state,j.attempt,j.until_time,
                       CASE WHEN j.state='done' AND j.role IN ('measure','linux','aggregate')
                            THEN j.result END,
                       CASE WHEN j.state='done' AND json_valid(j.result)
                            THEN json_type(j.result,'$.opinion.decision')='text' AND
                                 -- Match str.strip() without returning the decision or the reply.
                                 trim(json_extract(j.result,'$.opinion.decision'),
                                      char(9,10,11,12,13,28,29,30,31,32,133,160,5760,8192,8193,8194,8195,
                                           8196,8197,8198,8199,8200,8201,8202,8232,8233,8239,8287,12288))<>'' END
                FROM job j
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
            if role in opinions and decided:
                opinions[role] += 1
        if not groups:
            return data
        compare_starts = (len(groups) == 1 and len(runs) <= 1 and 'flow_plan' in tables
                          and single_development(conn, revision, groups))
        roles, remote, expired = lease_activity(scope, now)
        active = sum(roles.values())
        window = LeaseWindow()
        leases.update(active=active, active_by_role=roles, expired=expired,
                      active_by_kind=dict(model=remote, non_model=active-remote),
                      peak=lease_history(scope, observe=window.observe, tagged='flow_lease_kind' in tables)[0])
        events['count'] = window.count
        if window.ordered and window.count and valid_time(window.last - window.start):
            events['seconds'] = window.last - window.start

    # Run names need not match a log directory. Only use the exact registration
    # inherited by each call, including earlier attempts of a resumed batch.
    scopes = {identity([revision, name]) for name in groups}
    try:
        calls = recorded_calls(db.parent / 'usage.jsonl', 0, now, scopes=scopes)
        timings = []
        stats = call_stats(calls, codex_only=True, observe=timings.append if compare_starts else None)
        data['codex_tokens'] = stats['codex_tokens']
        if stats['calls']:
            # Share only aggregate timing. Outcome strings, task names and
            # arbitrary log fields do not belong in the public report.
            data['codex_calls'] = dict(count=stats['calls'], peak=stats['peak'],
                                       p50_seconds=stats['p50'], p95_seconds=stats['p95'],
                                       longest_seconds=stats['longest'])
            if len(timings) == stats['calls'] > LIMIT:
                timings.sort(key=lambda item: item[0])  # Stable receipt order for equal starts.
                data['codex_calls']['by_start_order'] = dict(
                    first=duration_summary(timings[:LIMIT]), later=duration_summary(timings[LIMIT:]))
    except OSError:
        pass  # Optional receipts may be unavailable. Never report an unreadable partial sum.
    data.update(queue='observed', groups=len(groups), nodes=sum(states.values()))
    complete = not unfinished and (not runs or len(groups) == len(runs))
    if complete:
        leases['observed'] = window.result(data['nodes'])
        if leases['observed']:
            leases['dispatch_time'] = window.dispatch_time()
            leases['observed_by_kind'] = window.by_kind()
            leases['model_time'] = window.model_time()
            if leases['model_time'] is not None:
                leases['above_base_seconds'] = round(window.above, 2)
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
    if events['seconds'] and complete and checks['scenarios'] and not checks['invalid_groups']:
        rate = checks['scenarios'] * 60 / events['seconds']
        if valid_time(rate):
            checks['scenarios_per_minute'] = round(rate, 2)
    return data


def render(data):
    lines = ['提交 ' + data['revision']]
    scope = '所选组' if data.get('selected_groups') else '同版'
    if data.get('selected_groups'):
        lines.append(f"仅统计指定的 {data['selected_groups']} 组")
    if not data['nodes']:
        empty = '所选组暂无节点记录' if data.get('selected_groups') else '该提交暂无节点记录'
        return '\n'.join(lines + ['本机队列不存在' if data['queue'] == 'missing' else empty])
    leases, window, field, advice = (data[k] for k in ('leases', 'events', 'regression', 'opinions'))
    roles, counts, by_role = leases['active_by_role'], field['counts'], advice['by_role']
    states = ' '.join(f"{label} {data['counts'][s]}" for s, label in STATES.items() if data['counts'].get(s))
    span = '未知' if window['seconds'] is None else f"{window['seconds']:.2f} 秒"
    rate = field['scenarios_per_minute']
    sample = leases.get('observed')
    if sample:
        lines.append(f"首次领取至末事件 {sample['seconds']:.2f} 秒 · 无租约空档 {sample['gap_seconds']:.2f} 秒"
                     f" · 平均占槽 {sample['mean_active']:.2f} · 每分钟 {sample['nodes_per_minute']} 个节点")
        dispatch = leases.get('dispatch_time')
        if dispatch:
            lines.append(f"首次领取至末次领取 {dispatch['first_to_last_claim_seconds']:.2f} 秒"
                         f" · 末次领取至末事件 {dispatch['after_last_claim_seconds']:.2f} 秒"
                         f" · 其中末段仅剩一个租约 {dispatch['single_lease_tail_seconds']:.2f} 秒")
            before = dispatch['model_at_limit_before_last_claim_seconds']
            if before is not None:
                lines.append(f"末次领取前模型达到或超过基础并发 {before:.2f} 秒")
            lines.append("领取含本地任务和重新领取，间隔可包含依赖等待及重试，无法据此推算就绪排队时长。")
        split = leases.get('observed_by_kind')
        if split:
            lines.append(f"模型租约峰值 {split['model']['peak']}，平均占槽 {split['model']['mean_active']:.2f}"
                         f" · 非模型租约峰值 {split['non_model']['peak']}，平均占槽 {split['non_model']['mean_active']:.2f}")
            timing = leases.get('model_time')
            if timing and timing['first_delay_seconds'] is not None:
                lines.append(f"首个模型租约在首次领取后 {timing['first_delay_seconds']:.2f} 秒开始"
                             f" · 有模型租约 {timing['active_seconds']:.2f} 秒"
                             f" · 模型并发 {timing['parallel_seconds']:.2f} 秒"
                             f" · 与非模型重叠 {timing['mixed_seconds']:.2f} 秒"
                             f" · 模型达到或超过基础并发 {timing['at_limit_seconds']:.2f} 秒")
                if leases.get('above_base_seconds') is not None:
                    lines[-1]+=f" · 超出基础并发 {leases['above_base_seconds']:.2f} 秒"
        else:
            lines.append("领取分类记录不完整，无法拆分历史租约。")
        lines.append("以上仅反映队列记录，无法推算主机空闲时间、CPU 利用率或人时。")
    calls = data.get('codex_calls')
    if calls:
        lines.append(f"{scope}可归属的 Codex 调用（至少 0.2 秒）共 {calls['count']} 次，峰值并发 {calls['peak']}"
                     f" · P50 {calls['p50_seconds']:.1f} 秒 · P95 {calls['p95_seconds']:.1f} 秒"
                     f" · 最长 {calls['longest_seconds']:.1f} 秒")
        order = calls.get('by_start_order')
        if order:
            lines.append("按调用开始时间排序，含重试，同刻沿用记录顺序。分组无法推断并发、席位或重试原因。")
            for label, part in (('前', order['first']), ('后续', order['later'])):
                lines.append(f"{label} {part['count']} 次 · P50 {part['p50_seconds']:.1f} 秒"
                             f" · P95 {part['p95_seconds']:.1f} 秒 · 最长 {part['longest_seconds']:.1f} 秒")
    usage = data.get('codex_tokens')
    if usage:
        totals = usage['totals']
        lines.append(f"{scope}可归属的 Codex 用量 · 已计量 {usage['measured']} 次 · 缺少用量 {usage['missing']} 次")
        if totals is None:
            lines.append("暂无可核对的 Token 数。")
        else:
            lines.append(f"已计量 Token · 输入 {totals['input_tokens']}（含缓存 {totals['cached_input_tokens']}）"
                         f" · 输出 {totals['output_tokens']} · 合计 {totals['total_tokens']}")
    current = leases.get('active_by_kind')
    if current:
        lines.append(f"当前有效租约 · 模型 {current['model']} · 非模型 {current['non_model']}")
    lines.extend([
        f"{data['groups']} 组 · {data['nodes']} 个节点 · {states}",
        f"尝试 {data['attempts']} 次，含重试 {data['retries']} 次 · {window['count']} 个事件，跨度 {span}",
        f"{scope}租约峰值 {leases['peak']}，当前 {leases['active']}，基础并发 {leases['shared_limit']}"
        + ('，自动模式按剩余资源调节上限' if leases.get('adaptive_max')=='auto' else
           f"，自动扩容上限 {leases['adaptive_max']}" if 'adaptive_max' in leases else ''),
        f"开发 {roles['development']} 验证 {roles['verification']} 复核 {roles['review']} 其他 {roles['other']}",
        f"回归 {field['scenarios']} 场景 · 通过 {counts['passed']} 跳过 {counts['skipped']} 失败 {counts['failed']}"
        f" · 核对 {field['checks']} 项 · 汇总不符 {field['invalid_groups']} 组",
        f"{scope}事件跨度内每分钟 {rate} 个场景，含跳过与失败" if rate is not None else "样本不足或尚未完成，暂不折算每分钟场景数",
        f"意见 {advice['total']} 条 · 开发 {by_role['develop']} 研判 {by_role['assess']} 拆分 {by_role['assign']}"
        f" 独立复核与反证 {advice['independent']}",
        "节点完成、回归结果和意见均不代表产品验收通过。",
    ])
    return '\n'.join(lines)
