"""Production-only batches. Existing receipts, leases and independent gates still apply."""
import ast
from collections import Counter, defaultdict
from functools import lru_cache
import io
from itertools import islice
import json
import re
from pathlib import Path
import subprocess
import sys
import time

from graph import Action, Flow, Halt, I, Result, Spec, identity, label
from agents import Invalid, N, git
from delivery import proof
from engine import exact_replacements
from field_suite import architecture_base
from investigate import BASE, CONTRACT, check_context, send
from ledger import catalog, implementation_workload, task_changes
import proposal_changes
import source_regions as regions
from proposal_scopes import CALLERS, IMPLEMENTATION
from proposals import SOURCE_BYTES, blob_index, blob_sizes, read_source, source_paths
from station import Plan

# Match the serialized envelope accepted by investigate.send, including JSON escapes.
DRAFT_LIMIT = 7200


def ready_topics(rows):
    ready = {r['id'] for r in rows if r['ready'] == 'ready'
             and r['status'] in ('待开发', '开发中', '部分完成')}
    return ready.intersection(topic for topic, *_ in IMPLEMENTATION)


def selected(rows, requested):
    # Each path has one owner per batch. No implicit expansion of an explicit selection.
    topics = ready_topics(rows)
    if requested:
        if not set(requested) <= topics:
            raise Halt('expected ready registered implementation topics')
        topics = set(requested)
    if not topics:
        raise Halt('no ready implementation topics')
    groups = {}
    for topic, key, goal, paths in IMPLEMENTATION:
        if topic in topics:
            if label(key) in groups or not paths:
                raise Halt('invalid implementation unit')
            groups[key] = topic, goal, paths
    return groups


def snapshot(revision):
    if git(N, 'rev-parse', 'HEAD') != revision or git(N, 'status', '--porcelain'):
        raise Halt('implementation requires the clean current revision')


def available(revision, rows, requested=(), *, cases=(), source_only=False, bindings=None):
    """Keep unrelated topics available when a source goes missing or outgrows its unit."""
    groups = selected(rows, requested)
    paths = set(source_paths(path for _, _, files in groups.values() for path in files))
    if cases:
        # Check path ownership across the topic, then size only the named
        # source units. A large sibling cannot enter the resulting plan.
        groups = restrict(groups, cases, owners=source_only)
        paths = {path for _, _, files in groups.values() for path in files}
    issues = {}

    def issue_key(topic, key):
        # Only draft work can proceed with part of a topic. Ordinary plans
        # and acceptance still consider the entire topic indivisible.
        return key if source_only else topic

    try:
        sizes = blob_sizes(revision, paths)
    except Halt:
        sizes = {}
        for key, (topic, _, files) in groups.items():
            try:
                sizes.update(blob_sizes(revision, set(files)))
            except Halt:
                issues[issue_key(topic, key)] = 'missing or invalid implementation unit ' + key
    for key, (topic, goal, files) in list(groups.items()):
        if issue_key(topic, key) in issues or sum(sizes[path] for path in files) <= SOURCE_BYTES:
            continue
        if not source_only or key not in regions.REGIONS or files != (regions.REGIONS[key][0],):
            reason = 'oversized implementation unit ' + key
            if source_only:
                cause = 'unregistered regions' if key not in regions.REGIONS else 'region path mismatch'
                reason += f' ({sum(sizes[path] for path in files)} > {SOURCE_BYTES} bytes, {cause})'
            issues[issue_key(topic, key)] = reason
            continue
        path, = files
        try:
            oid, _ = blob_index(revision, {path})[path]
            # Bound even the local read. Each editable owner and the optional
            # read-only tail have at most one ordinary source budget.
            count = len({owner for owner, _ in regions.REGIONS[key][1]})
            data = read_blobs({path: oid}, limit=count * SOURCE_BYTES)[path]
            parts = regions.intervals(key, data)
        except (Halt, UnicodeError) as exc:
            issues[issue_key(topic, key)] = 'invalid implementation regions ' + key + ': ' + str(exc)
            continue
        del groups[key]
        for child, spans in parts.items():
            if label(child) in groups:
                raise Halt('duplicate implementation region')
            groups[child] = topic, goal, files
            if bindings is not None:
                bindings[child] = [oid.decode('ascii'), [[a, b] for a, b, _ in spans]]
    if (cases or (requested and not source_only)) and issues:
        raise Halt('; '.join(issues.values()) if source_only else next(iter(issues.values())))
    eligible = {k:v for k,v in groups.items() if issue_key(v[0], k) not in issues}
    if source_only and requested and not cases:
        unavailable = set(requested) - {v[0] for v in eligible.values()}
        if unavailable:
            raise Halt('; '.join(reason for key, reason in issues.items()
                                 if groups[key][0] in unavailable))
    return (restrict(eligible, cases, source_only=True) if source_only and cases else eligible), issues


def require_ancestor(revision, since):
    if not isinstance(since, str) or not re.fullmatch('[a-f0-9]{40}', since):
        raise Halt('expected the full implementation comparison commit')
    try:
        common = git(N, 'merge-base', revision, since)
    except RuntimeError as exc:
        raise Halt('cannot read implementation comparison') from exc
    if common != since:
        raise Halt('implementation comparison must be an ancestor')


def comparison(since, revision):
    """Keep both pinned caller blob IDs from the same diff as the changed paths."""
    require_ancestor(revision, since)
    try:
        fields = git(N, 'diff', '--no-ext-diff', '--no-textconv', '--no-renames',
                     '--raw', '--no-abbrev', '-z', since, revision, '--').split('\0')
    except RuntimeError as exc:
        raise Halt('cannot read implementation comparison') from exc
    if fields.pop() or len(fields) % 2:
        raise Halt('truncated implementation comparison')
    delta = {}
    for header, path in zip(fields[::2], fields[1::2]):
        match = re.fullmatch(r':([0-7]{6}) ([0-7]{6}) ([a-f0-9]{40}) ([a-f0-9]{40}) [ADMT]', header)
        if not match or not path or path in delta:
            raise Halt('invalid implementation comparison')
        delta[path] = match.groups()
    return delta


def comparison_index(delta, paths):
    """Bind each regular side of the selected paths to its exact diff object."""
    index = {}
    for path in paths:
        old_mode, new_mode, old_id, new_id = delta[path]
        if old_mode in ('100644', '100755'):
            index[0, path] = old_id.encode('ascii')
        if new_mode in ('100644', '100755'):
            index[1, path] = new_id.encode('ascii')
    return index


def changed(groups, revision, rows, since, *, visited=False, parse_registry=None, source_only=False):
    """Filter work by registered inputs only. Prior results never carry over."""
    if since is None:
        return groups
    return _changed(groups, revision, rows, since, comparison(since, revision),
                    visited=visited, parse_registry=parse_registry, source_only=source_only)


def _changed(groups, revision, rows, since, delta, *, visited, parse_registry, registries=None, source_only=False):
    paths = delta.keys()
    if not groups:
        return groups
    registry = set()
    path = proposal_changes.REGISTRY
    if path in paths:
        index = comparison_index(delta, (path,))
        if len(index) != 2:
            return groups
        try:
            pair = (read_blobs(index, limit=proposal_changes.REGISTRY_BYTES) if registries is None else
                    {key: registries[oid] for key, oid in index.items()})
        except (OSError, ValueError):
            return groups
        owners = {regions.parent(key): group for key, group in groups.items()}
        registry = proposal_changes.changed_inputs(pair[0, path], pair[1, path], owners,
                                                   visited=visited, parse_registry=parse_registry)
        if registry == owners.keys():
            return groups
    prior, revised = rows, set()
    if 'docs/product/catalog.json' in paths:
        prior, revised = task_changes(N, since, revision)
    old = {r['id']: r for r in prior}
    current = {r['id']: r for r in rows}
    # A prior inbox may cover only a few topics at this revision. Keep every
    # sibling in those topics, without probing unrelated files in the old tree.
    topics = {topic for topic, _, _ in groups.values()}
    scoped = [row for row in prior if row['id'] in topics]
    previous = available(since, scoped, source_only=source_only)[0] if ready_topics(scoped) else {}
    specs = any(path.startswith('docs/specs/') for path in paths)
    before = linked_contracts(since, groups) if specs else {}
    after = linked_contracts(revision, groups) if specs else {}
    neighbors = {k for k in groups if any(p in paths for p, _ in caller_refs(k))}
    index = comparison_index(delta, caller_paths(neighbors) & paths)
    callers = {key: data.decode('utf-8') for key, data in read_blobs(index).items()}

    def affected(key, group):
        topic, _, files = group
        if key in regions.PARENTS and 'tools/hive/flow/source_regions.py' in paths:
            return True
        if regions.parent(key) in registry or key not in previous or topic in revised:
            return True
        if not paths.isdisjoint(files) or old[topic] != current[topic]:
            return True
        if before.get(key) != after.get(key):
            return True
        return any(excerpt(callers.get((0, path), ''), anchor) != excerpt(callers.get((1, path), ''), anchor)
                   for path, anchor in caller_refs(key) if path in paths)

    return {key: group for key, group in groups.items() if affected(key, group)}


def history_changes(comparisons, revision, rows, *, source_only=False):
    """Share only exact registry objects within a bounded set of verified diffs."""
    parse = lru_cache(maxsize=8)(proposal_changes.inputs)
    commits = iter(comparisons)
    path = proposal_changes.REGISTRY
    # At 128 KiB per registry, even 16 disjoint pairs need at most 4 MiB of blob data.
    while batch := tuple(islice(commits, 16)):
        if len(batch) == 1:
            commit, = batch
            yield commit, changed(comparisons[commit], revision, rows, commit, visited=True,
                                  parse_registry=parse, source_only=source_only)
            continue
        deltas = {commit: comparison(commit, revision) for commit in batch}
        objects = {}
        for delta in deltas.values():
            if path in delta:
                pair = comparison_index(delta, (path,))
                if len(pair) == 2:
                    objects.update((oid, oid) for oid in pair.values())
        try:
            registries = read_blobs(objects, limit=proposal_changes.REGISTRY_BYTES)
        except (OSError, ValueError):
            # Isolate a missing or oversized object. Unreadable pairs still replan.
            registries = None
        for commit, delta in deltas.items():
            yield commit, _changed(comparisons[commit], revision, rows, commit, delta,
                                   visited=True, parse_registry=parse, registries=registries, source_only=source_only)


def first_parent_order(revision):
    """Prove nearby ancestry in one bounded walk. Other pairs still need merge-base."""
    try:
        chain = git(N, 'rev-list', '--first-parent', '--max-count=512', revision, '--').splitlines()
    except RuntimeError:
        return {}
    if not chain or chain[0] != revision or len(set(chain)) != len(chain):
        return {}
    return {commit: index for index, commit in enumerate(chain)}


def select_inputs(groups, revision, rows, since, prior, *, unchanged=None, reasons=None, source_only=False):
    """Use one comparison per last seen revision, then pin ordinary case names."""
    if not prior:
        return changed(groups, revision, rows, since, source_only=source_only)
    if since is not None:
        raise Halt('choose --since or --prior-inbox')
    from development_summary import historical
    latest = {}
    seen = set()
    previous = order = None
    for source in prior:
        run = historical(source, source_only=source_only)
        commit, name = run['revision'], run['name']
        if (commit, name) in seen:
            raise Halt('duplicate development batch')
        seen.add((commit, name))
        if previous and previous != commit:
            if order is None:
                order = first_parent_order(revision)
            if previous not in order or commit not in order or order[previous] < order[commit]:
                require_ancestor(commit, previous)
        previous = commit
        for row in run['items']:
            key = row['case']
            if key in groups and row['task'] == groups[key][0]:
                # A later missing reply must remain eligible even after an
                # earlier successful visit to the very same inputs.
                latest[key] = dict(name=name, revision=commit, task=row['task'], develop=row['develop'])
    if not order or previous not in order:
        require_ancestor(revision, previous)
    comparisons = defaultdict(dict)
    for key, visit in latest.items():
        if visit['develop'] is not None:
            comparisons[visit['revision']][key] = groups[key]
    skip = {}
    for commit, delta in history_changes(comparisons, revision, rows, source_only=source_only):
        skip.update((key, latest[key]) for key in comparisons[commit] if key not in delta)
    if unchanged is not None:
        unchanged.update(skip)
    selected = {key: group for key, group in groups.items() if key not in skip}
    if reasons is not None:
        # Absence is relative to the supplied snapshots. A new owner of an
        # existing case has no visit under that name until it gets its own.
        reasons.update(unseen=[], missing=[], recheck=[])
        for key in sorted(selected):
            if key not in latest:
                reasons['unseen'].append(key)
            elif latest[key]['develop'] is None:
                reasons['missing'].append(key)
            else:
                reasons['recheck'].append(key)
    return selected


def check_cases(cases):
    if not isinstance(cases, (tuple, list)) or not all(isinstance(key, str) for key in cases):
        raise Halt('expected registered implementation cases')


def restrict(groups, cases, *, source_only=False, owners=False):
    """Apply a named subset only after checking the whole topic and comparison."""
    check_cases(cases)
    if not cases:
        return groups
    keys = {regions.parent(key) for key in cases} if owners else set(cases)
    if source_only:
        for owner in (set(cases) & regions.REGIONS.keys()) - groups.keys():
            children = {key for key in groups if regions.parent(key) == owner}
            if children:
                keys.remove(owner)
                keys.update(children)
    if not keys <= groups.keys():
        raise Halt('expected ready implementation cases within the selected scope')
    return {key: group for key, group in groups.items() if key in keys}


def source_plan(p, paths):
    """Bind this checkout to an impact plan, without creating an audit receipt."""
    snapshot(p.revision)
    base = architecture_base(p.revision, p.base)
    inputs = sorted(set(source_paths(paths)) | {'docs/product/catalog.json'})
    # context() has already matched each editable file against its pinned blob.
    # Check the plan driver and its catalog as well, even with clean filters.
    script = 'tools/architecture_check.py'
    index = blob_index(p.revision, {script, 'tools/architecture_gate.py', 'docs/product/catalog.json'})
    for path, data in read_blobs({path: oid for path, (oid, _) in index.items()}).items():
        target = N / path
        if target.resolve() != N.resolve() / path or target.read_bytes() != data:
            raise Halt('static plan input differs from candidate')
    cmd = [sys.executable, '-B', script, 'plan', '--base', base, '--json']
    for path in inputs:
        cmd.extend(('--path', path))
    try:
        report = json.loads(subprocess.check_output(cmd, cwd=N, timeout=1200))
    except (OSError, subprocess.SubprocessError, ValueError) as exc:
        raise Halt('source-only architecture plan failed') from exc
    snapshot(p.revision)
    if (not isinstance(report, dict) or report.get('base') != base or report.get('candidate') != 'worktree'
            or not isinstance(report.get('changed'), list) or not set(inputs).issubset(report['changed'])
            or report.get('errors') != [] or not isinstance(report.get('impact'), dict)):
        raise Halt('invalid source-only architecture plan')
    return dict(revision=p.revision, base=base, paths=inputs, impact=identity(report['impact']))


def plan(name, revision, topics, *, since=None, cases=(), workload=None, prior=(), unchanged=None,
         source_only=False, unavailable=None):
    import engine
    import investigate
    import proposals
    snapshot(revision)
    rows = catalog(N, revision)
    # Compare the full eligible scope before applying historical case filters.
    named = cases if source_only and since is None and not prior else ()
    bindings = {}
    groups, issues = available(revision, rows, topics, cases=named, source_only=source_only, bindings=bindings)
    if source_only and cases and not named:
        check_cases(cases)
        for key in cases:
            owner = regions.parent(key)
            if owner in issues:
                raise Halt(issues[owner])
    if source_only and not cases and unavailable is not None:
        unavailable.update(issues)
    if not groups:
        raise Halt('; '.join(issues.values()) if source_only else next(iter(issues.values())))
    groups = select_inputs(groups, revision, rows, since, prior, unchanged=unchanged, source_only=source_only)
    groups = restrict(groups, cases, source_only=source_only)
    if not groups:
        detail = ' (' + '; '.join(issues.values()) + ')' if source_only and issues else ''
        raise Halt('no changed implementation inputs' + detail)
    scripts = [Path(f).read_text() for f in (
        __file__, engine.__file__, investigate.__file__, proposals.__file__, proposal_changes.__file__)]
    callers = {key: caller_refs(key) for key in groups if caller_refs(key)}
    bounds = {key: bindings[key] for key in groups if key in bindings}
    # Freeze even an implicit draft selection. Replaying a partial topic
    # checks exactly those owners, regardless of other unavailable siblings.
    keys = sorted(groups) if cases or prior or source_only else ()
    base = architecture_base(revision, BASE)
    signature = [scripts, CONTRACT, groups, callers, base, since, keys]
    if source_only:
        signature.append('source-only')
        if bounds:
            signature.extend([Path(regions.__file__).read_text(), bounds])
    contract = identity(signature)
    owners = Counter(row[0] for row in groups.values())
    if workload is not None:
        workload.update(implementation_workload(owners))
    return Plan(name, revision, 'develop', topics=sorted(owners),
                contract=contract, since=since, cases=keys, source_only=source_only)


def resolve(p):
    if (not p.topics or plan(p.name, p.revision, p.topics, since=p.since, cases=p.cases,
                             source_only=p.source_only).record() != p.record()):
        raise Halt('implementation scope or baseline changed')


def read_blobs(index, *, limit=None):
    """Read pinned blobs together. For bounded inputs check all sizes before reading any body."""
    if not index:
        return {}
    request = b''.join(oid + b'\n' for oid in index.values())

    def batch(mode):
        try:
            return io.BytesIO(subprocess.check_output(
                ['git', 'cat-file', mode], input=request, cwd=N, stderr=subprocess.DEVNULL))
        except subprocess.CalledProcessError as exc:
            raise Halt('cannot read implementation blobs') from exc

    def size(response, oid):
        line = response.readline()
        header = line.split()
        if (not line.endswith(b'\n') or len(header) != 3
                or header[:2] != [oid, b'blob'] or not header[2].isdigit()):
            raise Halt('unexpected implementation blob')
        return int(header[2])

    if limit is not None:
        headers = batch('--batch-check')
        sizes = {path: size(headers, oid) for path, oid in index.items()}
        if headers.read(1) or max(sizes.values()) > limit:
            raise Halt('invalid or oversized implementation blob')
    response = batch('--batch')
    contents = {}
    for path, oid in index.items():
        length = size(response, oid)
        if limit is not None and length != sizes[path]:
            raise Halt('implementation blob size changed')
        contents[path] = response.read(length)
        if response.read(1) != b'\n':
            raise Halt('truncated implementation blob')
    if response.read(1):
        raise Halt('unexpected trailing implementation data')
    return contents

def linked_contracts(revision, groups):
    """Only current specification lines that link directly to a unit's production files."""
    owners = defaultdict(set)
    for key, (_, _, paths) in groups.items():
        for path in paths:
            owners[path].add(key)
    lines = {key: [] for key in groups}
    documents = {}
    for record in git(N, 'ls-tree', '-r', revision, '--', 'docs/specs').splitlines():
        match = re.fullmatch(r'100644 blob ([0-9a-f]+)\t(docs/specs/[\w.-]+\.md)', record)
        if match:
            documents[match[2]] = match[1].encode('ascii')
    for doc, data in read_blobs(documents).items():
        for line in data.decode('utf-8', errors='replace').splitlines():
            paths = re.findall(r'\]\(\.\./\.\./([^:#)\s]+)(?:(?:::|#)[^)\s]+)?\)', line)
            for key in {key for path in paths for key in owners.get(path, ())}:
                lines[key].append(f'{doc} {line}')
    return lines


def caller_refs(key):
    return regions.REFERENCES.get(key, ()) + CALLERS.get(regions.parent(key), ())


def caller_paths(groups):
    return set(source_paths({path for key in groups for path, _ in caller_refs(key)}))


def caller_text(revision, groups):
    """Read only registered, regular blobs. Never follow a symlink or use a dirty neighbor."""
    paths = caller_paths(groups)
    if not paths:
        return {}
    records = git(N, '--literal-pathspecs', 'ls-tree', revision, '--', *sorted(paths))
    index = {}
    for record in records.splitlines():
        match = re.fullmatch(r'100(?:644|755) blob ([0-9a-f]+)\t(.+)', record)
        if match and match[2] in paths:
            index[match[2]] = match[1].encode('ascii')
    return {path: data.decode('utf-8') for path, data in read_blobs(index).items()}


def excerpt(text, anchor):
    """Quote a file, function, complete Python branch or paired markup lines."""
    if not anchor:
        return text
    lines = text.splitlines(keepends=True)
    definition = isinstance(anchor, str) and anchor.startswith('def ')
    branch = isinstance(anchor, str) and anchor.startswith('if ') and anchor.endswith(':')
    if definition or branch:
        # Match Python syntax without importing build scripts. An if node
        # owns all of its elif/else arms, including platform-specific routing.
        try:
            tree = ast.parse(text)
        except (SyntaxError, ValueError, RecursionError):
            return ''
        if branch:
            matches = [node for node in ast.walk(tree) if isinstance(node, ast.If)
                       and lines[node.lineno - 1].strip() == anchor]
        else:
            matches = [node for node in tree.body if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))
                       and anchor == f'def {node.name}(']
        if len(matches) != 1:
            return ''
        node = matches[0]
        start = node.decorator_list[0] if definition and node.decorator_list else node
        return ''.join(lines[start.lineno - 1:node.end_lineno])
    if isinstance(anchor, tuple):
        opening, closing = anchor
        hits = [i for i, line in enumerate(lines) if line.strip() == opening]
    else:
        closing = None
        hits = [i for i, line in enumerate(lines) if anchor in line]
    if len(hits) != 1:
        return ''
    start = hits[0]
    indent = re.match(r'[ \t]*', lines[start])[0]
    for i in range(start + 1, len(lines)):
        if closing is not None:
            # A missing close cannot borrow a sibling's closing tag.
            line = lines[i].rstrip()
            if not line or line.startswith((indent + ' ', indent + '\t')):
                continue
            return ''.join(lines[start:i+1]) if line == indent + closing else ''
        if lines[i].rstrip() in (indent + '}', indent + '};'):
            return ''.join(lines[start:i+1])
    return ''


def context(p, *, coverage=None):
    rows = {r['id']: r for r in catalog(N, p.revision)}
    jobs = {}
    if p.source_only:
        candidates, _ = available(p.revision, rows.values(), p.topics,
                                  cases=p.cases if p.since is None else (), source_only=True)
    else:
        candidates = selected(rows.values(), p.topics)
    eligible = changed(candidates, p.revision, rows.values(), p.since, source_only=p.source_only)
    groups = restrict(eligible, p.cases, source_only=p.source_only)
    contracts = linked_contracts(p.revision, groups)
    callers = caller_text(p.revision, groups)
    paths = {path for _, _, files in groups.values() for path in files}
    index = blob_index(p.revision, paths)
    pinned = read_blobs({path: oid for path, (oid, _) in index.items()})
    for key, (topic, goal, paths) in groups.items():
        if p.source_only and key in regions.PARENTS:
            path, = paths
            source = regions.RegionSource(N, key, path, index[path][0], pinned[path])
        else:
            source = read_source(N, paths)
        # A clean index alone cannot prove the contents of an ignored or filtered file.
        for path, text in source.items():
            if pinned[path] != text.encode():
                raise Halt('implementation files do not match the candidate')
        row = rows[topic]
        if isinstance(source, regions.RegionSource):
            goal = regions.GOALS[key]
        brief = (f"{topic} {row['title']}\n要求 {row['contract']}\n验收 {row['acceptance']}\n"
                 f"本组 {goal}。只据所给生产源码，不推断其他端。")
        if p.source_only:
            brief += '\n仅作源码提案。未运行正式预检，不构成验收或合入批准。'
        job = topic, row['risk'], brief, source
        room = check_context(f"{CONTRACT}\n基线 {p.base} 候选 {p.revision}\n{prompt(job)}", 'develop')
        spec_count = 0
        if contracts[key]:
            notes = '\n只读规范\n' + '\n'.join(contracts[key])
            # Never split a rule, drop a source file or grow the editable set.
            if len(notes.encode()) <= room:
                brief += notes
                room -= len(notes.encode())
                spec_count = len(contracts[key])
        refs = caller_refs(key)
        # Charge the shared instruction only when the first complete quote fits.
        header = '\n相邻生产代码摘录'
        previous = None
        skipped = []
        for position, (path, anchor) in enumerate(refs, 1):
            quote = excerpt(callers.get(path, ''), anchor)
            own = path in source and (not isinstance(source, regions.RegionSource)
                                      or any(quote in part for _, _, part in source.parts))
            if not quote or own:
                skipped.append(dict(position=position, path=path,
                                    reason='editable' if own and quote else 'unavailable'))
                continue
            # A skipped quote never selects a new file in the visible prompt.
            label = '同文件摘录' if path == previous else f'只读 {path}'
            notes = f'{header}\n{label}\n{quote}'
            cost = len(notes.encode())
            if cost <= room:
                brief += notes
                room -= cost
                header = ''
                previous = path
            else:
                skipped.append(dict(position=position, path=path, reason='budget', extra_bytes=cost-room))
        if coverage is not None:
            # Count the exact serialized prompt, without storing source or anchor text in the receipt.
            coverage[key] = dict(bytes_left=room, files=len(source), spec_lines=len(contracts[key]),
                                 spec_included=spec_count, callers=len(refs),
                                 callers_included=len(refs)-len(skipped), skipped=skipped)
            if isinstance(source, regions.RegionSource):
                coverage[key].update(blob=source.blob, editable_lines=source.ranges())
        jobs[key] = topic, row['risk'], brief, source
    snapshot(p.revision)
    return jobs


def prompt(job, *, compact=False):
    _, _, brief, source = job
    # Keep retry guidance no larger than the reserved first-attempt budget.
    guidance = ('前稿超限。仅修首要风险，复用接口，守权限、数据和协议。仅改可编辑文件，禁测试、命令、过渡层或新文件。'
                if compact else '优先高风险，连续实现。复用接口，守住权限、数据和协议。只改可编辑文件，不写测试、命令、过渡层或新文件。')
    return (brief + '\n' + guidance
            + '必填字符串(各1-1200字)\n'
            'decision=implement(可达缺口)|covered(已覆盖)|blocked(缺调用或约束证据)\n'
            'finding=入口、触发顺序、后果及邻居缺口\n'
            'check=集中正反验证，勿称已执行或验收\n'
            '仅 implement 附有序 edits 数组(1-10项) {"file":"可编辑相对路径","old":"唯一短原文","new":"完整替换"}。'
            'old/new 非空，保留缩进换行，每对共限4500字符。'
            f'JSON 含键、标点、转义限{DRAFT_LIMIT}字符。\n'
            + (source.visible() if isinstance(source, regions.RegionSource) else
               '\n'.join(f'可编辑文件 {path}\n{text}' for path, text in source.items())))


def validate(answer, source):
    checked_changes(answer, source)
    return answer


def checked_changes(answer, source):
    """Validate once and derive the proposed final texts in memory, without writing them."""
    if not isinstance(answer, dict) or answer.get('decision') not in ('implement', 'covered', 'blocked'):
        raise Invalid('expected an implementation decision')
    if len(json.dumps(answer, ensure_ascii=False)) > DRAFT_LIMIT:
        raise Invalid('oversize implementation draft')
    fields = {'decision', 'finding', 'check'}
    edit = answer['decision'] == 'implement'
    if set(answer) != (fields | {'edits'} if edit else fields):
        raise Invalid('unexpected implementation fields')
    if not all(isinstance(answer[k], str) and answer[k].strip() and len(answer[k]) <= 1200 for k in fields):
        raise Invalid('expected a concise finding and acceptance check')
    if edit:
        items = answer['edits']
        if not isinstance(items, list) or any(not isinstance(i, dict) or set(i) != {'file','old','new'} for i in items):
            raise Invalid('expected exact replacements')
        try:
            changes = exact_replacements(source, items)
            if isinstance(source, regions.RegionSource):
                source.check(items)
            return changes
        except Invalid:
            # Never leak a failed anchor into the station log.
            raise Invalid('invalid implementation replacements') from None
    return {}


def paired_checks(sample, started, *, blocked=None, observation=None, now=None):
    """Check the latest complete interval without changing any workload limits."""
    from adaptive import RESERVE, TTL
    if now is None:
        now = time.monotonic()
    reading = sample.read(now)
    elapsed = now - started
    if observation is not None:
        observation['seconds'] = elapsed
    # Two independent architecture checks spawn compilers and tests. Allow
    # 512 MiB per process tree in addition to the ordinary model reserve.
    if not 0 < elapsed < TTL:
        reasons = ['sample_age']
    elif reading is None:
        reasons = ['missing_sample']
    else:
        cpu, available = reading
        idle, room = sample.idle_cores, sample.process_room
        checks = (('cpu', cpu <= .70), ('idle_cores', idle >= 2),
                  ('memory', available >= RESERVE + 2 * (512 << 20)),
                  ('process_room', room is not None and room >= 2))
        reasons = [key for key, enough in checks if not enough]
        if observation is not None:
            # Report only the gate inputs, without rounding a value across its threshold.
            observation.update(cpu=cpu, idle_cores=idle, available_bytes=available, process_room=room)
    if blocked is not None:
        blocked.extend(reasons)
    return not reasons


def production_paths(jobs):
    return {path for *_, files in jobs.values() for path in files}


def prepare_master(p, *, coverage=None):
    """Run the controller's own check under the fresh batch definition lock."""
    if p.source_only:
        raise Halt('master preparation requires regular development')
    from field_intake import preflight
    paths = production_paths(context(p, coverage=coverage))
    return preflight(p.name, N, p.revision, architecture_base(p.revision, p.base), paths, master_only=True)


class Development:
    def __init__(self, p, registry, *, paired=None):
        self.name = p.name
        self.source_only = p.source_only
        if self.source_only:
            coverage = {}
            self.jobs = context(p, coverage=coverage)
            report = source_plan(p, production_paths(self.jobs))
            report['context'] = coverage
            print('development source plan', json.dumps(report), file=sys.stderr, flush=True)
            self._register(p, registry)
            return
        from field_intake import preflight
        if paired is not None:
            from load_sample import Sampler
            sample = Sampler()
            started = time.monotonic()
            sample.read(started)
        coverage = {}
        self.jobs = context(p, coverage=coverage)
        paths = production_paths(self.jobs)
        blocked = ['not_reserved'] if paired is None else []
        observation = None if paired is None else {}
        recheck = None
        staggered = False
        retries = {}
        if paired is not None:
            last = time.monotonic()
            if not paired_checks(sample, started, blocked=blocked, observation=observation, now=last):
                # Keep the initial decision intact. A recovered interval may
                # admit the worker while the master's own report is in flight.
                def recheck(master_done):
                    nonlocal last, staggered
                    now = time.monotonic()
                    reasons, latest = [], {}
                    ready = paired_checks(sample, last, blocked=reasons, observation=latest, now=now)
                    last = now
                    retries.update(count=retries.get('count', 0) + 1, blocked_by=reasons, sample=latest)
                    # A sample can finish after the master. Only record an
                    # early start if the caller will take that path.
                    staggered = ready and not master_done()
                    return staggered
        base = architecture_base(p.revision, p.base)
        before = time.monotonic()
        state = 'failed'
        seats = None
        try:
            seats = preflight(p.name, N, p.revision, base, paths, paired=paired, recheck=recheck)
            state = 'returned'
        finally:
            # Observe only the call, including any wait for the other report.
            # A diagnostic must not mask a failed preflight or imply approval.
            elapsed = time.monotonic() - before
            note = dict(mode='serial' if blocked else 'parallel', state=state,
                        seconds=round(elapsed, 6), blocked_by=blocked, sample=observation)
            if retries:
                note['resample'] = retries
                if staggered:
                    note['mode'] = 'staggered'
            if state == 'returned':
                note['context'] = coverage
            if isinstance(seats, dict):
                note['seats'] = seats
            stream = sys.stderr
            if stream is not None:
                try:
                    stream.write('development preflight ' + json.dumps(note) + '\n')
                    stream.flush()
                except (OSError, ValueError):
                    pass
        self._register(p, registry)

    def _register(self, p, registry):
        snapshot(p.revision)
        action = Action(self.work, True, version=identity([p.contract, self.jobs]))
        self.flow = Flow(registry.db, p.name, p.revision, p.base, {'develop': action},
                         max_depth=0, max_nodes=len(self.jobs))
        self.flow.add([Spec(key, 'develop', {'case': key}, risk=risk)
                       for key, (_, risk, _, _) in self.jobs.items()])

    def work(self, ctx):
        key = ctx.spec.params['case']
        job = self.jobs[key]
        compact = getattr(ctx, 'oversize_retry', False) and ctx.attempt > 1
        answer, stamp = send(ctx, N, prompt(job, compact=compact), self.name, 'develop')
        snapshot(ctx.revision)
        proposal = validate(answer, job[-1])
        meta = proof((I / stamp['receipt']).with_suffix('.meta.json'))
        result = dict(task=job[0], case=key, proposal=proposal, opinion={'decision': proposal['decision']},
                      meta=meta, **stamp)
        if compact:
            result['compact_retry'] = True
        if self.source_only:
            result['source_only'] = True
        return Result(result)
