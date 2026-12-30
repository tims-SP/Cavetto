"""Local, read-only proposal triage. No draft is an executable or a product gate."""
from collections import Counter, defaultdict
from difflib import unified_diff
import json
import re

from graph import I, OVERSIZE_FAILURE, Halt, encode, label
from agents import N, digest, git
from investigate import CONTRACT
from ledger import DB, catalog, check_links, implementation_workload, snapshot, valid_time
from proposals import CASES, SCOPES, description, plan, prompt, read_source, validate
from rechecks import details
from station import Registry


def require(ok):
    if not ok:
        raise Halt('inconsistent proposal, review or field evidence')


def baseline(c, revision, base, root, *, fields=None):
    """The borrowed checkout need not be the field which actually ran this case."""
    sql = """SELECT f.name, j.result FROM flow_run f JOIN flow_plan p USING(name)
        JOIN flow_node n ON n.run=f.name JOIN job j USING(id)
        WHERE f.revision=? AND f.base=? AND f.state='open' AND json_extract(p.spec,'$.mode')='test'
          AND j.role='aggregate' AND j.state='done' ORDER BY f.name"""
    facts = defaultdict(list)
    failed = defaultdict(list)
    for name, raw in c.execute(sql, (revision, base)):
        if fields is not None and name not in fields:
            continue
        field = Registry.registered(c, name)
        require((field.revision, field.base) == (revision, base))
        result = json.loads(raw)
        # Failed fields cannot supply a positive baseline.
        if result['failed']:
            links = check_links([result])
            require(links and set(links.values()) == {'verified'})
            for key in result['failed']:
                failed[label(key)].append(name)
            continue
        mapping, cases = details(root, name, json.loads(field.record()), result)
        for key, (path, task) in mapping.items():
            item = cases[key][-1]
            require(task in field.topics or not field.topics)
            facts[(key, task, path)].append(dict(field=name, verdict=item['verdict'],
                                                tests=item['tests'], skips=item['skips']))
    return facts, failed


def passed_once(evidence):
    return len(evidence) == 1 and evidence[0]['verdict'] == 'passed'


def reusable_topics(db, revision, base, root, owners):
    """An older checkout may be gone. Match every scoped case using its receipts."""
    if not owners:
        return set()
    with snapshot(db, detached=True) as c:
        if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone():
            return set()
        try:
            facts, failed = baseline(c, revision, base, root, fields=set().union(*owners.values()))
        except (OSError, ValueError, KeyError, IndexError, TypeError):
            # Reject historical reuse for this selection. Explicit inspection
            # still reports the broken record and unrelated fields can run.
            return set()
    matches = defaultdict(list)
    for key, _, _ in SCOPES:
        task, _, path = CASES[key]
        if task in owners:
            matches[task].append(key not in failed and passed_once(facts.get((key, task, path), ())))
    return {task for task, checks in matches.items() if all(checks)}


def checked_answer(row, batch, key, seen, root):
    role = row['role']
    if not row['result']:
        require(row['state'] in ('ready', 'running', 'blocked', 'stale'))
        return None
    result = json.loads(row['result'])
    if batch.mode == 'develop' and row['state'] != 'done':
        # Retrying keeps the last scheduler failure, including while a new
        # lease is running. These records contain no usable model reply.
        state = row['state']
        require(role == 'develop' and state in ('ready', 'running', 'blocked', 'stale'))
        require(isinstance(result, dict) and all(isinstance(v, str) for v in result.values()))
        require(set(result) == {'type', 'reason'} or (state == 'blocked' and set(result) == {'stop'})
                or (state == 'stale' and not result))
        return None
    # A completed developer waits for its child and retains the original receipt.
    require(row['state'] == 'done' or
            (role == 'develop' and row['state'] in ('waiting', 'blocked', 'stale')))
    require(isinstance(result, dict) and result.get('case') == key and result.get('task') in batch.topics)
    if getattr(batch, 'source_only', False):
        require(batch.mode == 'develop' and role == 'develop' and result.get('source_only') is True)
    else:
        require('source_only' not in result)
    if 'compact_retry' in result:
        require(batch.mode == 'develop' and role == 'develop' and result['compact_retry'] is True
                and row['attempt'] > 1)
    out = root / result['receipt']
    require(out.parent == root / 'logs' / 'flow-artifacts' / batch.name
            and re.fullmatch('[a-f0-9]{32}[.]json', out.name) and out not in seen)
    seen.add(out)
    meta = out.with_suffix('.meta.json')
    require(result['meta']['path'] == str(meta.relative_to(root)))
    records = []
    for path, sha in ((out, result['sha256']), (meta, result['meta']['sha256'])):
        require(path.resolve() == path and path.is_file() and path.stat().st_size <= 65536)
        data = path.read_bytes()
        require(digest(data) == sha)
        records.append(json.loads(data))
    answer, stamp = records
    require(stamp['role'] == role and stamp['exit'] == 0 and stamp['prompt_sha256'] == result['prompt'])
    require(answer == result['proposal'] and result['opinion'] == {'decision': answer['decision']})
    allowed = ('implement', 'test', 'covered', 'blocked') if role == 'develop' else (
        'exercise', 'revise', 'reject', 'blocked')
    require(answer['decision'] in allowed)
    return result


def verify_context(batch, key, entry, scope, develop, review):
    """Reconstruct the original input before showing any private text."""
    path, goal = scope
    topic, _, test = CASES[key]
    source = read_source(N, (path, test))
    for role, result, parent in [('develop', develop, None), ('review', review, develop)]:
        if result is None:
            continue
        require(result['task'] == topic)
        validate(result['proposal'], source, role)
        body = prompt(description(entry, goal), source, parent)
        expected = f"{CONTRACT}\n基线 {batch.base} 候选 {batch.revision}\n{body}"
        require(digest(expected.encode()) == result['prompt'])
    return test


def nodes(c, batch, root):
    sql = """SELECT n.id, n.parent, n.definition, j.role, j.state, j.result, j.attempt
             FROM flow_node n JOIN job j USING(id) WHERE n.run=? ORDER BY n.id"""
    roles, seen, blocked = defaultdict(dict), set(), set()
    for row in c.execute(sql, (batch.name,)):
        spec = json.loads(row['definition'])
        key, role = label(spec['params']['case']), row['role']
        parent = batch.name + ':' + key
        require(role == spec['role'] and role in ('develop', 'review') and role not in roles[key])
        require((row['id'], row['parent']) == ((parent, None) if role == 'develop'
                else (parent + '/independent', parent)))
        record = checked_answer(row, batch, key, seen, root)
        if record and record.get('compact_retry'):
            require(c.execute("""SELECT 1 FROM event WHERE id=? AND attempt=?
                                 AND state='ready' AND note=? LIMIT 1""",
                              (row['id'], row['attempt']-1, encode(OVERSIZE_FAILURE))).fetchone())
        roles[key][role] = record
        if row['state'] in ('blocked', 'stale'):
            blocked.add(key)
    return roles, blocked


def next_step(develop, review, evidence):
    if not develop:
        return 'await-developer'
    if develop in ('covered', 'blocked'):
        return develop
    if not review:
        return 'await-review'
    if review != 'exercise':
        return review
    if not passed_once(evidence):
        return 'verify-baseline'
    return 'exercise'


def workload(items):
    """Count registered task owners separately from the selected groups and their next steps."""
    counts = defaultdict(Counter)
    for row in items:
        counts[row['task']][row['next']] += 1
    summary = implementation_workload({task: sum(steps.values()) for task, steps in counts.items()})
    for task, steps in counts.items():
        summary['by_task'][task]['next_counts'] = dict(steps)
    return summary


def receipt_progress(items):
    """A task can be read early only after all its selected groups have replied."""
    tasks = set()
    missing = defaultdict(list)
    changes = defaultdict(list)
    received = 0
    for item in sorted(items, key=lambda row: (row['task'], row['case'])):
        task = item['task']
        tasks.add(task)
        # Both a scheduler failure and an explicit model response can be
        # blocked. Only checked_answer supplied a decision in the latter case.
        if item['develop'] is None:
            missing[task].append(item['case'])
        else:
            received += 1
            if item['next'] == 'assemble':
                changes[task].append(item['case'])
    complete = sorted(tasks.difference(missing))
    return dict(received=received, complete_tasks=complete, missing=dict(missing),
                preview={task:changes[task] for task in complete if task in changes})


def receipt_timing(c, name, items):
    """Observe a whole verified batch, including any waits and retries before its last reply."""
    if not items or any(item['develop'] is None for item in items):
        return None
    owners = {name + ':' + item['case']: item['task'] for item in items}
    registered, = c.execute('SELECT created FROM flow_plan WHERE name=?', (name,)).fetchone()
    if not valid_time(registered) or registered < 0:
        return None
    first = None
    last = registered
    claims, finished, ready = {}, set(), {}
    sql = """SELECT e.id, e.at, e.state, e.attempt, j.attempt
             FROM event e JOIN flow_node n USING(id) JOIN job j USING(id)
             WHERE n.run=? ORDER BY e.rowid"""
    for key, at, state, attempt, final in c.execute(sql, (name,)):
        # Only use clocks in queue order. A pause can return an attempt to
        # ready and reuse its number. A terminal reply needs a matching lease.
        if key not in owners or key in finished or not valid_time(at) or at < last:
            return None
        last = at
        if state == 'running':
            if key in claims or type(attempt) is not int or attempt < 1:
                return None
            if first is None:
                first = at
            claims[key] = attempt
        else:
            claimed = claims.pop(key, None)
            if state == 'done':
                if claimed is None or claimed != attempt or attempt != final:
                    return None
                finished.add(key)
                ready[owners[key]] = at
    if finished != owners.keys():
        return None
    elapsed = last - registered
    return dict(registered_to_first_claim_seconds=round(first - registered, 3),
                first_claim_to_last_reply_seconds=round(last - first, 3),
                elapsed_seconds=round(elapsed, 3),
                ready_before_end_seconds={task:round(last - ready[task], 3) for task in sorted(ready)})


def preview(proposal, source, changes):
    """Show the net effect of all ordered edits, preserving line endings in JSON."""
    files = []
    for path, after in sorted(changes.items()):
        before = source[path]
        if before == after:
            continue
        lines = unified_diff(before.splitlines(keepends=True), after.splitlines(keepends=True), n=2)
        # Paths come from the frozen job. Omit the two synthetic file headers.
        files.append(dict(path=path, before_sha256=digest(before.encode()), after_sha256=digest(after.encode()),
                          lines=list(lines)[2:]))
    return dict(finding=proposal['finding'], check=proposal['check'], files=files)


def implementation(batch, run, pairs, blocked, current, case, detail):
    """Recheck the same source and receipt without manufacturing a review or a field."""
    from development import checked_changes, context, prompt as brief, resolve, snapshot as clean
    active = current and run['state'] == 'open'
    if active:
        resolve(batch)
        jobs = context(batch)
        require(pairs.keys() == jobs.keys())
    items = []
    for key, pair in sorted(pairs.items()):
        require(set(pair) == {'develop'})
        record = pair['develop']
        decision = record['proposal']['decision'] if record else None
        require(decision in (None, 'blocked', 'covered', 'implement'))
        topic = record['task'] if record else None
        if active:
            job = jobs[key]
            if record:
                require(topic == job[0])
                changes = checked_changes(record['proposal'], job[-1])
                prompt = brief(job, compact=record.get('compact_retry', False))
                body = f"{CONTRACT}\n基线 {batch.base} 候选 {batch.revision}\n{prompt}"
                require(digest(body.encode()) == record['prompt'])
            topic = job[0]
        if case and case != key:
            continue
        step = 'assemble' if decision == 'implement' else decision or 'await-developer'
        if key in blocked:
            step = 'blocked'
        item = dict(case=key, task=topic, develop=decision, next=step if active else 'inactive')
        if detail:
            # Derive review priority and ownership from the pinned catalog and
            # scope. A model's proposed edits never set or expand either one.
            item.update(risk=job[1], paths=sorted(job[-1]))
        if detail == 'diffs' and record:
            item['untrusted_preview'] = preview(record['proposal'], job[-1], changes)
        elif (case or detail) and record:
            item['untrusted_drafts'] = {'develop':record['proposal']}
        items.append(item)
    if detail:
        items.sort(key=lambda item: (-item['risk'], item['task'], item['case']))
    if active:
        clean(batch.revision)
    result = dict(name=batch.name, revision=batch.revision, mode=batch.mode, state=run['state'],
                  current=current, next_counts=dict(Counter(r['next'] for r in items)),
                  workload=workload(items) if active else None, items=items)
    if active and case is None:
        result['receipts'] = receipt_progress(items)
    return with_selection(result, batch)


def with_selection(result, batch):
    if getattr(batch, 'source_only', False):
        result['source_only'] = True
    if batch.since is not None:
        result['since'] = batch.since
    if batch.cases:
        result['cases'] = batch.cases
    return result


def registered_summary(c, batch):
    """The scheduler may still be preparing the registered plan. No leases or answers yet."""
    from development import context, resolve, snapshot as clean
    # A missing run for existing jobs is not an empty queue. Never fall
    # back from an incomplete receipt or a stale run to a fresh plan.
    if c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_node'").fetchone():
        require(not c.execute("SELECT 1 FROM flow_node WHERE run=? LIMIT 1", (batch.name,)).fetchone())
    for table in ('job','event'):
        require(not c.execute(f"SELECT 1 FROM {table} WHERE id GLOB ? LIMIT 1",
                              (batch.name + ':*',)).fetchone())
    resolve(batch)
    jobs = context(batch)
    items = [dict(case=key, task=job[0], develop=None, next='await-dispatch')
             for key, job in sorted(jobs.items())]
    clean(batch.revision)
    result = dict(name=batch.name, revision=batch.revision, mode=batch.mode, state='registered',
                  current=True, items=items, next_counts={'await-dispatch':len(items)},
                  workload=workload(items), receipts=receipt_progress(items), timing=None)
    return with_selection(result, batch)


def _inspect(c, name, case, root, detail, summary):
    batch = Registry.registered(c, name)
    if detail and (case is not None or batch.mode != 'develop'):
        raise Halt('expected one implementation batch without a case filter')
    require(batch.mode in ('develop','proposals'))
    has_runs = c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone()
    run = has_runs and c.execute("SELECT revision,base,state FROM flow_run WHERE name=?", (name,)).fetchone()
    if summary and batch.mode == 'develop' and run is None:
        return registered_summary(c, batch)
    require(run and tuple(run[:2]) == (batch.revision, batch.base))
    current = git(N, 'rev-parse', 'HEAD') == batch.revision and not git(N, 'status', '--porcelain')
    active = current and run['state'] == 'open'
    if (case or detail) and not active:
        raise Halt('private text requires an active batch at the clean current revision')
    pairs, blocked = nodes(c, batch, root)
    if case and label(case) not in pairs:
        raise Halt('unknown proposal case')
    if batch.mode == 'develop':
        report = implementation(batch, run, pairs, blocked, current, case, detail)
        if active and case is None:
            report['timing'] = receipt_timing(c, name, report['items'])
        return report
    field = Registry.registered(c, batch.observation)
    require((field.mode, field.revision, field.base) == ('test', batch.revision, batch.base))
    if active:
        require(plan(name, field, batch.topics).record() == batch.record())
        topics = {row['id']: row for row in catalog(N, batch.revision)}
        scopes = {key: (path, goal) for key, path, goal in SCOPES if CASES[key][0] in batch.topics}
        require(pairs.keys() == scopes.keys())
    observations, failed = baseline(c, batch.revision, batch.base, root)
    items = []
    for key, pair in sorted(pairs.items()):
        dev = pair['develop']
        rev = pair.get('review')
        first = dev['proposal']['decision'] if dev else None
        second = rev['proposal']['decision'] if rev else None
        require(('review' in pair) == (first in ('implement', 'test')))
        require(not rev or dev['task'] == rev['task'])
        if active:
            task = CASES[key][0]
            path = verify_context(batch, key, topics[task], scopes[key], dev, rev)
            observed = observations.get((key, task, path), [])
        else:
            task = dev['task'] if dev else None
            observed = [fact for (k, t, _), group in observations.items()
                        if (k, t) == (key, task) for fact in group]
        if case and case != key:
            continue
        step = 'blocked' if key in blocked else next_step(first, second, [] if key in failed else observed)
        item = dict(case=key, task=task, develop=first, review=second, baseline=observed,
                    failed_fields=failed.get(key, []), next=step if active else 'inactive')
        if case:
            item['untrusted_drafts'] = {role: row['proposal'] for role, row in pair.items() if row}
        items.append(item)
    if active:
        require(git(N, 'rev-parse', 'HEAD') == batch.revision and not git(N, 'status', '--porcelain'))
    return dict(name=name, revision=batch.revision, observation=field.name, state=run['state'],
                current=current, next_counts=dict(Counter(r['next'] for r in items)),
                workload=workload(items) if active else None, items=items)


def inspect_batch(name, case=None, *, drafts=False, diffs=False, summary=False, db=DB, root=I):
    if summary and (case is not None or drafts or diffs):
        raise Halt('expected a whole public batch for summary')
    if drafts and diffs:
        raise Halt('choose drafts or diffs')
    detail = 'diffs' if diffs else 'drafts' if drafts else None
    try:
        with snapshot(db, detached=True) as c:
            return _inspect(c, name, case, root, detail, summary)
    except Halt:
        raise
    except (OSError, ValueError, KeyError, IndexError, TypeError) as exc:
        raise Halt('invalid proposal records') from exc
