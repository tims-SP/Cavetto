"""Read the current implementation inbox and explicitly selected public snapshots."""
from collections import Counter, defaultdict
import json
from itertools import chain
from pathlib import Path
import re

from graph import Halt, encode, label
from ledger import catalog_progress
from proposal_inbox import receipt_progress, workload


def historical(path, *, source_only=False):
    """Validate the public projection only. No queue access or receipt reuse across checkouts."""
    from engine import unique_object
    try:
        source = Path(path)
        if not source.is_file():
            raise ValueError
        raw = json.loads(source.read_text(encoding='utf-8'), object_pairs_hook=unique_object)
        # Source-only receipts are advisory. Only an explicitly selected
        # source-only continuation can use them to avoid a duplicate visit.
        if 'source_only' in raw and (not source_only or raw.pop('source_only') is not True):
            raise ValueError
        if (raw['mode'] != 'develop' or raw['state'] != 'open' or raw['current'] is not True
                or not re.fullmatch('[0-9a-f]{40}', raw['revision'])
                or set(raw) - {'name','revision','mode','state','current','items','next_counts',
                               'workload','receipts','timing','cases','since'}):
            raise ValueError
        label(raw['name'])
        items = raw['items']
        if not isinstance(items, list) or not items:
            raise ValueError
        cases = set()
        for row in items:
            if (set(row) != {'case','task','develop','next'} or label(row['case']) in cases
                    or not re.fullmatch('[A-Z0-9-]{1,60}', row['task'])):
                raise ValueError
            cases.add(row['case'])
            expected = {'implement':'assemble', 'blocked':'blocked', 'covered':'covered', None:'blocked'}
            if row['next'] != expected[row['develop']]:
                raise ValueError
        if 'cases' in raw and raw['cases'] != sorted(cases):
            raise ValueError
        if 'since' in raw and not re.fullmatch('[0-9a-f]{40}', raw['since']):
            raise ValueError
        if raw.get('timing') is not None and not isinstance(raw['timing'], dict):
            raise ValueError
        # A single failed --case has no private text. Without the full
        # receipt summary it is indistinguishable from a legacy whole run.
        if 'receipts' not in raw and len(items) == 1 and items[0]['develop'] is None:
            raise ValueError
        counts = dict(Counter(row['next'] for row in items))
        if (encode(raw['next_counts']) != encode(counts)
                or ('workload' in raw and encode(raw['workload']) != encode(workload(items)))
                or ('receipts' in raw and encode(raw['receipts']) != encode(receipt_progress(items)))):
            raise ValueError
    except (KeyError, TypeError, ValueError, OSError, RecursionError) as exc:
        raise Halt('expected a public, finished development inbox') from exc
    return raw


def summarize(current, prior):
    if current.get('mode') != 'develop' or not current['current'] or current['state'] not in ('registered','open'):
        raise Halt('summary requires a current development batch at the clean current revision')
    seen = set()
    tasks = Counter()
    groups = Counter()
    replies = Counter()
    distinct = defaultdict(set)
    registered = 0
    # History is caller-ordered. A missing reply supersedes an earlier answer
    # for that task/group, even when both batches use the same revision.
    latest = {}
    previous = (historical(path, source_only=current.get('source_only') is True) for path in prior)
    for batch in chain(previous, (current,)):
        key = batch['revision'], batch['name']
        if key in seen:
            raise Halt('duplicate development batch')
        seen.add(key)
        tasks.update({r['task'] for r in batch['items']})
        for row in batch['items']:
            registered += 1
            group = row['task'], row['case']
            latest[group] = row['develop']
            if row['develop'] is not None:
                groups[group] += 1
                replies[row['next']] += 1
                distinct[row['next']].add(group)
    last = Counter(latest.values())
    received = sum(groups.values())
    totals = dict(batches=len(seen), task_appearances=sum(tasks.values()), tasks=len(tasks),
                  registered=registered, received=received, distinct_groups=len(groups),
                  repeat_replies=received-len(groups), next_counts=dict(replies),
                  distinct_by_next={k:len(v) for k,v in distinct.items()})
    totals['mean_tasks'] = round(sum(tasks.values()) / len(seen), 2)
    totals['mean_replies'] = round(received / len(seen), 2)
    return dict(name=current['name'], revision=current['revision'], state=current['state'],
                **({'source_only': True} if current.get('source_only') is True else {}),
                workload=current['workload'],
                receipts=current['receipts'], timing=current['timing'],
                catalog=catalog_progress(current['revision'], since=current.get('since')),
                prior_snapshots=len(prior), totals=totals,
                last_by_group=dict(groups=len(latest), implement=last['implement'], covered=last['covered'],
                                   blocked=last['blocked'], missing=last[None]))


def render(data):
    work, progress, clock = data['workload'], data['receipts'], data['timing']
    totals, product = data['totals'], data['catalog']
    lines = [f"{data['name']}  {data['revision']}",
             f"本批 {work['tasks']} 项任务，{work['groups']} 组，收到 {progress['received']} 组回复，"
             f"{len(progress['complete_tasks'])} 项任务回复已齐"]
    if data.get('source_only') is True:
        lines.append('仅含源码提案（source_only）。未执行正式预检，不能据此确认验收。')
    if data['state'] == 'registered':
        lines.append('已登记，尚未派发。当前没有执行记录，无法据此判断预检结果。')
    for task, cases in progress['preview'].items():
        lines.append(f"可复核建议  {task}  {', '.join(cases)}")
    for task, cases in progress['missing'].items():
        status = '待派发' if data['state'] == 'registered' else '缺少回复'
        lines.append(f"{status}  {task}  {', '.join(cases)}")
    if clock:
        lines.append(f"登记到首次领取 {clock['registered_to_first_claim_seconds']} 秒，"
                     f"首次领取到最后回复 {clock['first_claim_to_last_reply_seconds']} 秒，"
                     f"共 {clock['elapsed_seconds']} 秒")
    if data['prior_snapshots']:
        lines.append(f"另含 {data['prior_snapshots']} 份指定的历史快照，未重新验证历史证据")
    lines.append(f"共 {totals['batches']} 批，{totals['task_appearances']} 次任务覆盖，"
                 f"{totals['tasks']} 项不同任务，{totals['received']} 次回复，"
                 f"{totals['distinct_groups']} 个不同组，{totals['repeat_replies']} 次重复覆盖")
    if data['prior_snapshots']:
        lines.append(f"含当前批次，平均每批覆盖 {totals['mean_tasks']} 项任务，已收 {totals['mean_replies']} 组回复")
        last = data['last_by_group']
        lines.append(f"按传入顺序取每组最后一次登记，本批排在最后。共 {last['groups']} 组，"
                     f"建议实现 {last['implement']} 组，已有覆盖 {last['covered']} 组，"
                     f"受阻 {last['blocked']} 组，无回复 {last['missing']} 组。")
    for step, title in [('assemble','累计实现建议'), ('covered','累计已有覆盖回复'), ('blocked','累计受阻回复')]:
        lines.append(f"{title} {totals['next_counts'].get(step,0)} 次，涉及 "
                     f"{totals['distinct_by_next'].get(step,0)} 组")
    lines.append(f"当前产品目录已验证 {product['verified']}/{product['total']}，"
                 f"待验证 {product['pending']} 项。回复和建议不计入验收。")
    if changes := product.get('changes'):
        lines.append(f"相对 {changes['since']} 的产品目录变化已发生在本批派发前，涵盖整个目录。")
        for kind, title in [('newly_verified','新增验收通过'), ('reopened','重新待验收'),
                            ('added','新增任务'), ('removed','移除任务')]:
            ids = changes[kind]
            lines.append(f"{title} {len(ids)} 项" + ("  " + ", ".join(ids) if ids else ""))
    return '\n'.join(lines)
