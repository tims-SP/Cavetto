"""Choose the next finite set of executable suites in the current product queue.

This only reserves work. An existing declaration (including one awaiting a platform,
review or operator) prevents a duplicate but never counts as evidence or approval.
The child consumes one exact certificate, subject to the normal dependency gate.
"""
from tree_paths import checkout_root, has_workspace, workspace_space
import json,os,shutil,sys,time
from pathlib import Path
from collections import Counter,defaultdict
from contextlib import ExitStack
from graph import LIMIT,Halt,identity,I
from capacity import current
from station import Plan,Registry,scoped
from field_intake import make
from field_suite import CASES
import rust_cases
from platform_choice import linux_needed
from ledger import catalog,lease_state,snapshot
from agents import git,N
from investigate import BASE
from workshop import exclusive
from load_sample import cgroup_scopes

def declarations(c,revision,base,mode):
    """Read immutable declarations, even those without a run or with a paused run."""
    for name,spec,stamp in c.execute('SELECT name,spec,stamp FROM flow_plan ORDER BY name'):
        if identity(spec)!=stamp:raise Halt('invalid registry digest')
        data=json.loads(spec)
        if data.get('mode')!=mode or (data.get('revision'),data.get('base'))!=(revision,base):continue
        plan=Plan(**data)
        if name!=plan.name or plan.record()!=spec:raise Halt('invalid suite declaration')
        Registry.check_edges(c,plan)
        yield plan

def occupied(c,revision,base):
    owners=defaultdict(list)
    for plan in declarations(c,revision,base,'test'):
        for t in plan.topics or {row[0] for row in CASES.values()}:
            owners[t].append(plan.name)
    return dict(owners)

MAX_WIDTH=100

def check_limits(width,groups):
    if (width!='auto' and (type(width)!=int or not 1<=width<=MAX_WIDTH)) or type(groups)!=int or not 1<=groups<=4:
        raise ValueError('width 1..100, groups 1..4')

def effective_workers():
    """Fit each local suite to available CPUs and visible cgroup v2 ancestors."""
    try:
        count=len(os.sched_getaffinity(0))
    except (AttributeError,NotImplementedError,OSError):
        count=getattr(os,'process_cpu_count',os.cpu_count)() or 1
    limit=min(LIMIT,max(1,count))
    if sys.platform!='linux':return limit
    try:
        # Keep the original root fallback for static worker sizing only.
        for scope in cgroup_scopes() or [Path('/sys/fs/cgroup')]:
            try:quota,period=(scope/'cpu.max').read_text().split()
            except FileNotFoundError:continue
            period=int(period)
            if period<=0:return 1
            if quota!='max':limit=min(limit,max(1,int(quota)//period))
    except (OSError,ValueError):
        return 1
    return limit

def missing_tools(topics,cases=CASES):
    """Mirror test_ios_picker.test_uikit_link's explicit skip gate. Never run a test here."""
    picker=cases.get('ios_picker')
    if picker and picker[0] in topics and (sys.platform!='darwin' or not shutil.which('xcrun')):
        return [dict(topic=picker[0],case='ios_picker',reason='test_uikit_link requires macOS and Xcode (xcrun)')]
    return []

def priority(row):
    return -row['risk'],-len(row['unlocks']),-row['critical'],-row['downstream']

def choose(rows,owners,*,width=25,groups=1,topics=(),linux=True,cases=CASES,available_mib=None,
           local_ready=False,cargo_first=False,proposal_revision=None):
    check_limits(width,groups)
    allowed=set(topics)
    if allowed-{r['id'] for r in rows}:raise ValueError('unknown catalog topic')
    sizes=Counter(r[0] for r in cases.values())
    pending=[];held={};unregistered=[];covered={}
    for t in sorted(rows,key=lambda x:(priority(x),x['id'])):
        k=t['id']
        if allowed and k not in allowed:continue
        if t['ready']!='ready':held[k]=t['ready']
        elif k in owners:covered[k]=owners[k]
        elif not sizes[k]:unregistered.append(k)
        else:pending.append(k)
    deferred=missing_tools(pending,cases) if local_ready else []
    if deferred:
        excluded={issue['topic'] for issue in deferred}
        pending=[t for t in pending if t not in excluded]
    automatic=width=='auto'
    if automatic:width=balanced_width(pending,sizes,groups,available_mib,cargo_first=cargo_first)
    batches,remaining=partition(pending,sizes,width,groups,available_mib,cargo_first=cargo_first)
    order=None
    if (proposal_revision and automatic and not (owners or topics or remaining) and groups>1):
        batches,order=group_tied_proposals(rows,pending,sizes,batches,width,groups,available_mib,
                                          cargo_first,linux,cases,proposal_revision)
    for b in batches:b['linux']=bool(linux and linux_needed(b['topics'],cases))
    result=dict(batches=batches,remaining=remaining,reserved=covered,unregistered=unregistered,held=held)
    if order:result['proposal_order']=order
    if deferred:result['deferred_tools']=deferred
    if automatic:result['auto_width']=dict(target=width if batches else None,groups=len(batches))
    return result

def partition(pending,sizes,width,groups,available_mib,*,cargo_first=False):
    batches=[]
    cold = (checkout_mib(pending) if cargo_first and available_mib is not None
            and rust_cases.TOPICS.intersection(pending) else None)
    # The width is a target number of cases. Never split a topic or weaken its gate.
    while pending and len(batches)<groups:
        take=[];count=0
        # Keep Cargo's cold build, cache budget and failures independent of
        # Node/Python checks. Preserve priority order within each group.
        rust = pending[0] in rust_cases.TOPICS
        # A single refill can still fit a plain group while Cargo is cold.
        # Leave skipped topics in priority order for the next selection.
        if (rust and available_mib is not None and CHECKOUT_MIB <= available_mib < checkout_mib(pending[:1])
                and any(topic not in rust_cases.TOPICS for topic in pending)):
            rust = False
        # Keep every plain group that still leaves room for the first cold build.
        advance = not rust and cold is not None and cold <= available_mib < cold + CHECKOUT_MIB
        if advance:rust=True
        if rust:cold=None
        for topic in pending:
            if count>=width:break
            if (topic in rust_cases.TOPICS)!=rust:continue
            take.append(topic);count+=sizes[topic]
        pending=[topic for topic in pending if topic not in take]
        if available_mib is not None:available_mib-=checkout_mib(take)
        batches.append(dict(topics=take,cases=count))
        if advance:batches[-1]['cargo_first']=True
    return batches,pending

def fitting(available,costs):
    selected=[]
    for i,need in enumerate(costs):
        if available is not None:
            if need>available:continue
            available-=need
        selected.append(i)
    return selected

def balanced_width(pending,sizes,groups,available,*,cargo_first=False):
    """Keep the widest plan's admitted topics and checkout order, then balance case counts."""
    def profile(target):
        batches,_=partition(pending,sizes,target,groups,available,cargo_first=cargo_first)
        costs=tuple(checkout_mib(b['topics']) for b in batches)
        selected=fitting(available,costs)
        scope=frozenset(t for i in selected for t in batches[i]['topics'])
        load=sorted((batches[i]['cases'] for i in selected),reverse=True)
        return (costs,scope),load
    width=MAX_WIDTH
    shape,best=profile(width)
    if len(best)<2:return width
    # Only rank in-memory partitions. No new declarations, checkouts or preflights.
    for target in range(MAX_WIDTH-1,0,-1):
        candidate,load=profile(target)
        if candidate==shape and load<best:
            width,best=target,load
    return width

def group_tied_proposals(rows,pending,sizes,batches,width,groups,available,cargo_first,linux,cases,revision):
    """Try one tied boundary only when it eliminates an entire later proposal group."""
    import proposals
    unchanged=batches,None
    selected=fitting(available,[checkout_mib(b['topics']) for b in batches])
    if not selected or len(selected)>=groups or len(selected)==len(batches):return unchanged
    def admitted(plan):
        return {t for i in selected for t in plan[i]['topics']}
    wanted=proposals.ready(rows,()) & set(pending)
    before=admitted(batches)
    missing=wanted-before
    if not missing or not wanted & before:return unchanged

    # Swap the name tie-break only within one priority and one build class.
    ranks={row['id']:priority(row) for row in rows}
    def bucket(t):return ranks[t],t in rust_cases.TOPICS
    boundary={bucket(t) for t in missing}
    if len(boundary)!=1:return unchanged
    tied={t for t in pending if bucket(t) in boundary}
    if not tied & before:return unchanged
    # A whole topic may cross the soft width. Place shorter eligible topics first.
    ordered=iter(sorted(tied,key=lambda t:(t not in wanted,sizes[t] if t in wanted else 0,t)))
    trial=[next(ordered) if t in tied else t for t in pending]
    alternative,left=partition(trial,sizes,width,groups,available,cargo_first=cargo_first)
    if left or len(alternative)!=len(batches):return unchanged
    def shape(b):
        topics=b['topics']
        return (checkout_mib(topics),linux and linux_needed(topics,cases),b.get('cargo_first'),
                [t for t in topics if t not in tied])
    if any(shape(a)!=shape(b) for a,b in zip(batches,alternative)):return unchanged
    after=admitted(alternative)
    # A smaller pair must not push a larger proposal back across the same boundary.
    if not wanted<=after or after-before!=missing or not before-after:return unchanged
    if balanced_width(trial,sizes,groups,available,cargo_first=cargo_first)!=width:return unchanged
    if proposals.oversize(revision,wanted):return unchanged
    return alternative,dict(earlier=sorted(missing),later=sorted(before-after))

def pairs(revision,base,selection,*,workers=None):
    for b in selection['batches']:
        topics=tuple(sorted(b['topics']))
        inputs=[base,revision,topics,b['linux']]
        if workers is not None:inputs.append(workers)
        token=revision[:10]+'-'+identity(inputs)[:12]
        test=Plan('field-'+token,revision,topics=topics,base=base,linux=b['linux'],workers=workers)
        review=make('assess-'+token,test)
        b.update(field=test.name,assessment=review.name)
        yield test,review

MIB=1024*1024
# A complete Node and compatibility checkout can exceed 396 MiB before the
# SDK materializes a package, an offline project and separate debug maps.
# Count preparations outside the frontier as well as the primary test suite.
CHECKOUT_MIB=512
HEADROOM_MIB=960

def checkout_mib(topics):
    """Space for one new group, excluding headroom and existing reservations."""
    return CHECKOUT_MIB + (rust_cases.TARGET_MIB if rust_cases.TOPICS.intersection(topics) else 0)

def installed(root, name):
    tree = checkout_root(root) / name
    return ((root/'plans'/name/'npm-deps').is_file() and
            all((tree/sub/'node_modules').is_dir() for sub in ('.','tools/node-compat')))


def disk_budget(c, wanted, root=I, *, reconnect=(), restoring=(), batches=()):
    """Share headroom across fresh reservations and unfinished cold checkouts."""
    have_runs = c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone()
    if have_runs:
        pending = c.execute("""SELECT p.name,p.spec FROM flow_plan p LEFT JOIN flow_run u USING(name)
            WHERE json_extract(p.spec,'$.mode') IN ('test','acceptance','delivery')
            AND (u.name IS NULL OR (u.state='open' AND (
                NOT EXISTS (SELECT 1 FROM flow_node n WHERE n.run=p.name) OR
                EXISTS (SELECT 1 FROM flow_node n JOIN job j USING(id)
                        WHERE n.run=p.name AND j.state IN ('ready','waiting','running')))))
            ORDER BY p.rowid""")
    else:
        pending = c.execute("""SELECT name,spec FROM flow_plan
            WHERE json_extract(spec,'$.mode') IN ('test','acceptance','delivery') ORDER BY rowid""")
    # A restored queue can have a completed build but neither installed tree.
    # Stable reservation order makes independent foreground selectors agree.
    missing = {}
    for name, spec in pending:
        plan = json.loads(spec)
        mib = 0 if installed(root,name) else CHECKOUT_MIB
        if plan['mode']=='test' and (not plan['topics'] or rust_cases.TOPICS.intersection(plan['topics'])):
            mib += rust_cases.TARGET_MIB
        if mib:missing[name] = mib
    # A completed field leaves the pending query, but an assessment may
    # still have to restore its cold checkout from a checkpoint.
    for name in restoring:
        if name not in missing and not installed(root,name):missing[name] = CHECKOUT_MIB
    free = workspace_space(root)//MIB
    available = free-HEADROOM_MIB
    deferred = set()
    for name, mib in missing.items():
        available -= mib
        if available<0:deferred.add(name)
    selected = fitting(available,(checkout_mib(batches[i] if batches else ()) for i in range(wanted)))
    result = dict(free_mib=free, headroom_mib=HEADROOM_MIB, checkout_mib=CHECKOUT_MIB,
                  reserved=len(missing), reserved_mib=sum(missing.values()), requested=wanted,
                  admitted=len(selected), selected=selected)
    if reconnect:
        result['deferred_space'] = [name for name in reconnect if name in deferred]
    return result


class _ToolsChanged(Halt):
    """No pair has been inserted. The definition locks must be released before regrouping."""

def reserve(registry,revision,base,plans,*,capacity=None,restoring=(),local_ready=False):
    """Commit test and review together. Recheck overlap under BEGIN IMMEDIATE."""
    with registry.pool.transaction() as c:
        # Selection and Git checks run outside this lock. A peer can have
        # paused admission while they were in progress.
        if current(c,time.time())==0:
            if capacity is not None:
                capacity.update(requested=len(plans),admitted=0,selected=[],paused=True)
            return []
        taken=set(occupied(c,revision,base))
        if local_ready:
            missing=missing_tools({t for field,_ in plans for t in field.topics})
            if missing:raise _ToolsChanged('local tools changed before reservation: '+json.dumps(missing))
        if capacity is not None:
            capacity.update(disk_budget(c,len(plans),restoring=restoring,batches=[p.topics for p,_ in plans]))
            plans=[plans[i] for i in capacity['selected']]
        added=[]
        for test,review in plans:
            if ((test.revision,test.base)!=(revision,base) or test.after or not test.topics
                or set(test.topics)&taken or make(review.name,test).record()!=review.record()):
                raise Halt('suite or dependencies changed while preparing')
            taken.update(test.topics)
            for p in (test,review):
                if not registry.insert(c,p):raise Halt('unexpected duplicate')
                added.append(p.name)
        return added

def trim(summary, capacity):
    summary['capacity']=capacity
    batches=summary['batches']
    summary['remaining'][:0]=[t for i,b in enumerate(batches) if i not in capacity['selected'] for t in b['topics']]
    summary['batches']=[batches[i] for i in capacity['selected']]
    order=summary.get('proposal_order')
    if order:
        included={t for b in summary['batches'] for t in b['topics']}
        if not set(order['earlier'])<=included or included.intersection(order['later']):
            del summary['proposal_order']
    if 'auto_width' in summary:summary['auto_width']['groups']=len(summary['batches'])

def frontier(*,apply=False,width=25,groups=1,linux=True,topics=(),revision=None,workers=None,restoring=(),budget=None,
             local_ready=False,cargo_first=False,group_proposals=False):
    registry=Registry()
    rev=revision or git(N,'rev-parse','HEAD')
    rows=catalog(sha=rev)
    with snapshot(registry.db) as c:
        owners=occupied(c,rev,BASE)
        fresh=group_proposals and not owners and not any(declarations(c,rev,BASE,'proposals'))
        if budget is None:budget=disk_budget(c,0,restoring=restoring)
    # This estimate only orders candidates. reserve() checks space again under the write lock.
    available=budget['free_mib']-budget['headroom_mib']-budget['reserved_mib']
    for retry in (False,True):
        summary=choose(rows,owners,width=width,groups=groups,linux=linux,topics=topics,available_mib=available,
                       local_ready=local_ready,cargo_first=cargo_first,proposal_revision=rev if fresh else None)
        plans=list(pairs(rev,BASE,summary,workers=workers))
        summary.update(revision=rev,base=BASE,added=[])
        if not apply or not plans:return summary
        with ExitStack() as stack:
            for name in sorted(p.name for pair in plans for p in pair):
                stack.enter_context(exclusive('definition-'+name))
                if has_workspace(I,name):raise Halt('unowned directory')
            for p,_ in plans:scoped(p)
            if git(N,'rev-parse','HEAD')!=rev or git(N,'status','--porcelain'):raise Halt('candidate moved')
            capacity={}
            try:
                summary['added']=reserve(registry,rev,BASE,plans,capacity=capacity,restoring=restoring,
                                         local_ready=local_ready)
            except _ToolsChanged:
                if retry:raise
                continue
            trim(summary,capacity)
            return summary


def local_batches(*, width, groups, workers, topics, linux, apply=True, review_selection=None, attached=(),
                  local_ready=False, cargo_first=False, group_proposals=False):
    """Reconnect matching open pairs first. Leave assessments to independent review."""
    if workers is not None and (type(workers) is not int or not 1 <= workers <= LIMIT):
        raise ValueError(f'expected 1..{LIMIT} local workers')
    check_limits(width,groups)
    if width=='auto' and not review_selection:raise ValueError('automatic width requires --auto')
    if local_ready and not review_selection:raise ValueError('--local-ready requires --auto')
    if cargo_first and not review_selection:raise ValueError('--cargo-first requires --auto')
    registry = Registry()
    revision = git(N, 'rev-parse', 'HEAD')
    if git(N, 'status', '--porcelain'):
        raise Halt('local selection requires a clean working tree')
    if review_selection and review_selection['revision'] != revision:
        raise Halt('candidate moved before local selection')
    due = review_selection['reviews'] if review_selection else []
    advisory = review_selection.get('advisory', {}) if review_selection else {}
    restoring = [advisory[name]['field'] if name in advisory else registry.load(name).after[0]
                 for name in due]
    if review_selection:
        restoring.extend(review_selection.get('restoring', ()))
    pending = []
    reviews = []
    requested = set(topics)
    candidates = registry.pending(local_only=True)
    with snapshot(registry.db) as c:
        budget = disk_budget(c, 0, reconnect=candidates, restoring=restoring)
    deferred = list(review_selection['deferred_space']) if review_selection else []
    for key in candidates:
        if len(pending) + len(due) == groups:
            break
        if key in attached or not key.startswith('field-' + revision[:10] + '-'):
            continue
        plan = registry.load(key)
        if (plan.mode != 'test' or plan.revision != revision or plan.base != BASE
                or not plan.topics or plan.after or (plan.linux and not linux)
                or (requested and not set(plan.topics) <= requested)
                or (workers is not None and (plan.workers or min(5, LIMIT)) != workers)):
            continue
        selected = {'batches': [dict(topics=plan.topics, linux=plan.linux)]}
        field, review = next(pairs(revision, BASE, selected, workers=plan.workers))
        if field.record() != plan.record():
            continue
        with snapshot(registry.db) as c:
            row = c.execute('SELECT spec,stamp FROM flow_plan WHERE name=?', (review.name,)).fetchone()
            if not row or tuple(row) != (review.record(), identity(review.record())):
                raise Halt('missing or changed paired assessment')
            Registry.check_edges(c, review)
        if key in budget.get('deferred_space', ()):
            deferred.append(key)
            continue
        pending.append(key)
        reviews.append(review.name)
    room = groups - len(pending) - len(due)
    result = frontier(apply=apply and bool(room), width=width, groups=room or 1, workers=workers,
                      topics=topics, linux=linux, revision=revision, restoring=restoring, budget=budget,
                      local_ready=local_ready,cargo_first=cargo_first and bool(room),
                      group_proposals=group_proposals and room==groups and not (attached or restoring or deferred))
    if not room:
        result['remaining'][:0] = [t for b in result['batches'] for t in b['topics']]
        result['batches'] = []
        if width=='auto':result['auto_width']=dict(target=None,groups=0)
    elif not apply:
        with snapshot(registry.db) as c:
            groups_to_check = [b['topics'] for b in result['batches']]
            trim(result, disk_budget(c, len(groups_to_check), restoring=restoring, batches=groups_to_check))
    if git(N, 'rev-parse', 'HEAD') != revision or git(N, 'status', '--porcelain'):
        raise Halt('candidate moved before dispatch')
    if deferred:
        result['deferred_space'] = deferred
        result.setdefault('capacity', {k:v for k,v in budget.items() if k!='deferred_space'})
    result.update(resuming=pending, fields=pending + [b['field'] for b in result['batches']],
                  reviews=reviews + [b['assessment'] for b in result['batches']])
    if review_selection:
        pairs_in_order = zip(result['fields'], result['reviews'], strict=True)
        result.update(pending_reviews=due, names=due + [n for pair in pairs_in_order for n in pair])
        if advisory:result['advisory'] = advisory
    return result

def autonomous(*, groups, width=25, workers=None, topics=(), linux=True, apply=False, revision=None,
               triage=False, propose=False, attached=(), local_ready=False, cargo_first=False, group_proposals=False,
               warming=None):
    """One finite allowance covers ready assessments, interrupted pairs and new suites."""
    if group_proposals and (not propose or width!='auto'):
        raise ValueError('--group-proposals requires --auto-width and --propose')
    attached = frozenset(attached)
    ready = pending_reviews(groups=groups, topics=topics, include_samples=True, attached=attached)
    if revision is not None and ready['revision'] != revision:
        raise Halt('candidate moved during autonomous admission')
    result = local_batches(width=width, groups=groups, workers=workers, topics=topics, linux=linux,
                           apply=apply, review_selection=ready, attached=attached, local_ready=local_ready,
                           cargo_first=cargo_first,group_proposals=group_proposals)
    if workers is not None:result['field_workers']=workers
    spare = groups - len(result['pending_reviews']) - len(result['fields'])
    if result.get('capacity', {}).get('paused'):
        return result
    if propose and spare > 0:
        import proposals
        wanted = proposals.ready(catalog(N, result['revision']), topics)
        if wanted:
            add_observer(result, Registry(), 'proposals', wanted, workers=workers, apply=apply,
                         attached=attached, warming=warming)
            spare -= int('proposals' in result)
    if triage and result['unregistered'] and spare > 0 and not result.get('capacity', {}).get('paused'):
        add_observer(result, Registry(), 'triage', set(result['unregistered']),
                     workers=workers, apply=apply, attached=attached)
    return result

def observer_name(kind, parent, topics):
    token = identity([parent.record(), sorted(topics)])
    return kind + '-' + parent.revision[:10] + '-' + token[:12]

def idle_source(registry, pending, alternatives, revision):
    """Tie-break only. Never create, restore or replace a checkout here."""
    if not alternatives:return
    from certify import check_tree, install_fingerprint
    with snapshot(registry.db) as c:
        busy={row[0] for row in c.execute("""WITH active(name) AS (SELECT value FROM json_each(?))
            SELECT source FROM flow_edge WHERE child IN (SELECT name FROM active)
            UNION SELECT json_extract(spec,'$.observation') FROM flow_plan WHERE name IN (SELECT name FROM active)""",
            (json.dumps(sorted(pending)),))}
    for name in sorted(alternatives-busy):
        try:
            target=checkout_root(I)/name
            check_tree(target,revision)
            marker=I/'plans'/name/'npm-deps'
            if (installed(I,name) and marker.resolve()==marker and marker.is_file()
                    and marker.read_text()==install_fingerprint(target,revision)):
                return name
        except (Halt,OSError,RuntimeError,UnicodeError):
            continue


def add_observer(result, registry, kind, wanted, *, workers, apply, attached=(), warming=None):
    """One observer can share an admitted checkout, never open another cold field."""
    from route_context import eligible
    from types import SimpleNamespace
    if kind == 'triage':
        from catalog_routes import plan
        mode, reserved = 'routes', 'routed'
    elif kind == 'proposals':
        from proposals import oversize, plan
        mode, reserved = 'proposals', 'proposed'
    else:
        raise Halt('unknown observer')
    revision = result['revision']
    with snapshot(registry.db) as c:
        known = list(declarations(c, revision, BASE, mode))
    # Include proposed pairs for previews. Outside this admission, reuse only
    # installed, successful field checkouts without running their suites again.
    parents = {field.name: field for field, _ in pairs(revision, BASE, result, workers=workers)}
    for name in result['resuming']:
        parents[name] = registry.load(name)
    pending = set(registry.pending())
    # A refill belongs to the same foreground. It can share the checkout
    # of an already admitted open pair, but must not start a second restore.
    restoring = {}
    observers = Counter(result[k]['field'] for k in ('proposals', 'triage') if k in result)
    for name in sorted(pending.intersection(attached)):
        active = registry.load(name)
        if (active.revision, active.base) != (revision, BASE):
            continue
        if active.mode in ('proposals', 'routes'):
            observers[active.observation] += 1
        elif active.mode == 'test' and name.startswith('field-' + revision[:10] + '-'):
            if installed(I, name):
                parents[name] = active
            else:
                restoring[name] = active
    # The checkout supplies source, not coverage. A different admitted field
    # may be running the matching tests in this same foreground.
    admitted = {topic for p in (*parents.values(), *restoring.values()) for topic in p.topics}
    passed = eligible(registry, SimpleNamespace(revision=revision, base=BASE))
    for name in passed:
        if not installed(I, name):
            continue
        field = registry.load(name)
        if (field.mode, field.revision, field.base) != ('test', revision, BASE):
            raise Halt(f'{kind} source does not match the selected revision')
        parents[name] = field
    if known:
        result[reserved] = {p.name: sorted(wanted.intersection(p.topics)) for p in known
                            if wanted.intersection(p.topics)}
    unattached = pending.difference(attached)
    deferred = {issue['topic'] for issue in result.get('deferred_tools', ())}
    fresh = sorted(wanted.difference(deferred, *(p.topics for p in known)))
    if not fresh and not any(p.name in unattached and set(p.topics) <= wanted for p in known):
        return
    if not parents:
        result[kind + '_deferred'] = 'need an admitted or installed successful field'
        return

    waiting = False
    for prior in known:
        parent = parents.get(prior.observation) or restoring.get(prior.observation)
        if (not parent or prior.name not in unattached or not set(prior.topics) <= wanted
                or prior.name != observer_name(kind, parent, prior.topics)):
            continue
        if prior.observation not in parents:
            # Another installed field cannot replace this observer's pinned source.
            waiting = True
            continue
        proposal = plan(prior.name, parent, prior.topics)
        if proposal.record() != prior.record():
            raise Halt(f'{kind} inputs changed')
        resumed = True
        break
    else:
        # Manual declarations, pauses, failed and completed observations all
        # reserve their topics. None of them are proof of product acceptance.
        if kind == 'proposals' and fresh:
            from proposal_inbox import reusable_topics
            prior = {t: result['reserved'][t] for t in fresh if t not in admitted and t in result['reserved']}
            covered = admitted | reusable_topics(registry.db, revision, BASE, I, prior)
            fresh = [topic for topic in fresh if topic in covered]
            issues = oversize(revision, fresh)
            if issues:
                result['proposals_oversize'] = issues
                excluded = {issue['topic'] for issue in issues}
                fresh = [topic for topic in fresh if topic not in excluded]
        if not fresh:
            if waiting:
                result[kind + '_deferred'] = 'waiting for the original field checkout'
            return
        # Observers hold the source's definition lock throughout preflight.
        # Spread new ones across admitted sources, preferring warm trees on ties.
        parent = min(parents.values(), key=lambda p: (observers[p.name], not installed(I, p.name)))
        # A warming assessment takes its own field's definition lock. An installed
        # successful peer can supply source without changing which cases are covered.
        if (kind=='proposals' and parent.name==warming and warming in pending and warming in attached
                and not observers[warming] and installed(I,warming)):
            options={n for n in passed if n in attached and n in parents and not observers[n] and n!=warming}
            alternative=idle_source(registry,pending,options,revision)
            if alternative:
                parent=parents[alternative]
                result['proposal_alternate_source']=True
        proposal = plan(observer_name(kind, parent, fresh), parent, fresh)
        resumed = False

    if apply and not resumed:
        with exclusive('definition-' + proposal.name):
            scoped(proposal)
            if has_workspace(I, proposal.name):
                raise Halt(f'unowned {kind} directory')
            if git(N, 'rev-parse', 'HEAD') != revision or git(N, 'status', '--porcelain'):
                raise Halt(f'candidate moved before {kind}')
            with registry.pool.transaction() as c:
                if current(c,time.time())==0:
                    result.setdefault('capacity', {})['paused']=True
                    return
                prior = declarations(c, revision, BASE, mode)
                if any(set(proposal.topics).intersection(p.topics) for p in prior):
                    raise Halt(f'{kind} already reserved')
                if not registry.insert(c, proposal):
                    raise Halt(f'duplicate {kind} declaration')
            result['added'].append(proposal.name)
    if git(N, 'rev-parse', 'HEAD') != revision or git(N, 'status', '--porcelain'):
        raise Halt(f'candidate moved during {kind}')
    result[kind] = dict(name=proposal.name, topics=proposal.topics,
                        field=proposal.observation, resuming=resumed)
    result['names'].append(proposal.name)

def interrupted_samples(registry, revision, requested, pending, attached=()):
    """Route a platform gap through the original blocked assessment, never credit it."""
    from partial_review import assess
    for name, gates in registry.blocked().items():
        if name in attached or name + '-local' in attached:
            continue
        if not name.startswith('assess-' + revision[:10] + '-') or list(gates.values()) != ['incomplete']:
            continue
        source = next(iter(gates))
        if source != 'field-' + name.removeprefix('assess-'):
            continue
        parent = registry.load(source)
        if (parent.mode != 'test' or parent.revision != revision or parent.base != BASE
                or not parent.topics or (requested and not set(parent.topics) <= requested)):
            continue
        selected = {'batches': [dict(topics=parent.topics, linux=parent.linux)]}
        field, review = next(pairs(revision, BASE, selected, workers=parent.workers))
        if field.record() != parent.record() or review.name != name:
            continue
        child = name + '-local'
        with snapshot(registry.db) as c:
            row = c.execute('SELECT spec,stamp FROM flow_plan WHERE name=?', (name,)).fetchone()
            if not row or tuple(row) != (review.record(), identity(review.record())):
                raise Halt('changed assessment at platform gap')
            Registry.check_edges(c, review)
            if c.execute('SELECT 1 FROM flow_run WHERE name=?', (name,)).fetchone():
                continue
            known = c.execute('SELECT 1 FROM flow_plan WHERE name=?', (child,)).fetchone()
            if known and child not in pending:
                continue
        # Same evidence gate as Routing.split. No positive scope on failed
        # cases, changed receipts, or a skip in every topic.
        try:
            sample, _, _, _ = assess(child, source, registry, root=I)
        except (KeyError, ValueError):
            continue
        if known and registry.load(child).record() != sample.record():
            raise Halt('changed advisory at platform gap')
        yield name, dict(field=source, name=child, topics=sample.topics)

def fully_leased(c, revision):
    """A running review still has work to share if a sibling is ready or a lease lapsed."""
    if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone():
        return set()
    now = time.time()
    leases = defaultdict(list)
    for name, until in c.execute("""SELECT n.run,j.until_time FROM job j JOIN flow_node n USING(id)
            JOIN flow_run r ON r.name=n.run
            WHERE j.state='running' AND r.state='open' AND r.revision=? AND r.base=?
            AND NOT EXISTS (SELECT 1 FROM flow_node x JOIN job y USING(id)
                            WHERE x.run=n.run AND y.state='ready')""", (revision, BASE)):
        leases[name].append(lease_state(until, now) == 'running')
    return {name for name, active in leases.items() if all(active)}

def pending_reviews(*, groups, topics=(), include_samples=False, attached=()):
    """Select complete pairs first. Only --auto may also request read-only samples."""
    if type(groups) is not int or not 1 <= groups <= 4:
        raise ValueError('groups 1..4')
    registry = Registry()
    revision = git(N, 'rev-parse', 'HEAD')
    requested = set(topics)
    if git(N, 'status', '--porcelain'):
        raise Halt('review selection requires a clean working tree')
    if requested and requested-{row['id'] for row in catalog(sha=revision)}:
        raise ValueError('unknown catalog topic')
    pending = registry.pending()
    # A review already requested by this foreground may still be restoring
    # its completed parent. Keep the space without spending another group.
    restoring = []
    for name in sorted(set(pending).intersection(attached)):
        plan = registry.load(name)
        if plan.mode == 'assess':
            restoring.append(plan.after[0])
        elif plan.mode == 'sample':
            restoring.append(plan.observation)
    with snapshot(registry.db) as c:
        slots = disk_budget(c, groups, restoring=restoring)['admitted']
        if include_samples and len(pending) > 1:
            # Keep creation order within each tier. A busy pair is still a
            # fallback when no other complete review fits this foreground.
            busy = fully_leased(c, revision)
            pending.sort(key=lambda name: name in busy)
    ready, deferred = [], []
    for name in pending:
        if len(ready) == groups:
            break
        if name in attached or not name.startswith('assess-' + revision[:10] + '-'):
            continue
        review = registry.load(name)
        if (review.mode != 'assess' or review.revision != revision or review.base != BASE
                or (requested and not set(review.topics) <= requested)):
            continue
        parent = registry.load(review.after[0])
        selected = {'batches': [dict(topics=parent.topics, linux=parent.linux)]}
        field, expected = next(pairs(revision, BASE, selected, workers=parent.workers))
        if field.record() != parent.record() or expected.record() != review.record():
            continue
        if not installed(I, field.name):
            if not slots:
                deferred.append(name)
                continue
            slots -= 1
        ready.append(name)
    advisory = {}
    if include_samples and len(ready) < groups:
        for name, sample in interrupted_samples(registry, revision, requested, set(pending), attached):
            if not installed(I, sample['field']):
                if not slots:
                    deferred.append(name)
                    continue
                slots -= 1
            advisory[name] = sample
            ready.append(name)
            if len(ready) == groups:
                break
    if git(N, 'rev-parse', 'HEAD') != revision or git(N, 'status', '--porcelain'):
        raise Halt('candidate moved before review')
    result = dict(revision=revision, reviews=ready, deferred_space=deferred)
    if restoring:result['restoring'] = restoring
    if advisory:result['advisory'] = advisory
    return result
