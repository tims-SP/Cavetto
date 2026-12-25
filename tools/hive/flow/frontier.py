"""Choose the next finite set of executable suites in the current product queue.

This only reserves work. An existing declaration (including one awaiting a platform,
review or operator) prevents a duplicate but never counts as evidence or approval.
The child consumes one exact certificate, subject to the normal dependency gate.
"""
from tree_paths import checkout_root, has_workspace, workspace_space
import json
from collections import Counter,defaultdict
from contextlib import ExitStack
from graph import LIMIT,Halt,identity,I
from station import Plan,Registry,scoped
from field_intake import make
from field_suite import CASES
from platform_choice import linux_needed
from ledger import catalog,snapshot
from agents import git,N
from investigate import BASE
from workshop import exclusive

def occupied(c,revision,base):
    """Read immutable declarations, even those without a run or with a paused run."""
    owners=defaultdict(list)
    for name,spec,stamp in c.execute('SELECT name,spec,stamp FROM flow_plan ORDER BY name'):
        if identity(spec)!=stamp:raise Halt('invalid registry digest')
        data=json.loads(spec)
        if data.get('mode')!='test' or (data.get('revision'),data.get('base'))!=(revision,base):continue
        plan=Plan(**data)
        if name!=plan.name or plan.record()!=spec:raise Halt('invalid suite declaration')
        Registry.check_edges(c,plan)
        for t in plan.topics or {row[0] for row in CASES.values()}:
            owners[t].append(name)
    return dict(owners)

def choose(rows,owners,*,width=25,groups=1,topics=(),linux=True,cases=CASES):
    if type(width)!=int or not 1<=width<=100 or type(groups)!=int or not 1<=groups<=4:
        raise ValueError('width 1..100, groups 1..4')
    allowed=set(topics)
    if allowed-{r['id'] for r in rows}:raise ValueError('unknown catalog topic')
    sizes=Counter(r[0] for r in cases.values())
    pending=[];held={};unregistered=[];covered={}
    for t in sorted(rows,key=lambda x:(-x['risk'],-len(x['unlocks']),-x['critical'],-x['downstream'],x['id'])):
        k=t['id']
        if allowed and k not in allowed:continue
        if t['ready']!='ready':held[k]=t['ready']
        elif k in owners:covered[k]=owners[k]
        elif not sizes[k]:unregistered.append(k)
        else:pending.append(k)
    batches=[]
    # The width is a target number of cases. Never split a topic or weaken its gate.
    while pending and len(batches)<groups:
        take=[];count=0
        while pending and count<width:
            topic=pending.pop(0)
            take.append(topic);count+=sizes[topic]
        use_linux=linux and linux_needed(take,cases)
        batches.append(dict(topics=take,cases=count,linux=bool(use_linux)))
    return dict(batches=batches,remaining=pending,reserved=covered,unregistered=unregistered,held=held)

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

def disk_budget(c,wanted,root=I):
    """Account for unmaterialized declarations from every candidate under the writer lock."""
    have_runs=c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone()
    if have_runs:
        pending=c.execute("""SELECT p.name FROM flow_plan p LEFT JOIN flow_run u USING(name)
            WHERE json_extract(p.spec,'$.mode') IN ('test','acceptance','delivery') AND u.name IS NULL""")
    else:
        pending=c.execute("""SELECT name FROM flow_plan WHERE json_extract(spec,'$.mode') IN ('test','acceptance','delivery')""")
    # checkout() only writes this marker when both pinned installs have completed.
    reserved=sum(not ((root/'plans'/name/'npm-deps').is_file() and
                 all((checkout_root(root)/name/sub/'node_modules').is_dir() for sub in ('.','tools/node-compat')))
                 for name, in pending)
    free=workspace_space(root)//MIB
    slots=max(0,(free-HEADROOM_MIB)//CHECKOUT_MIB-reserved)
    return dict(free_mib=free,headroom_mib=HEADROOM_MIB,checkout_mib=CHECKOUT_MIB,
                reserved=reserved,requested=wanted,admitted=min(wanted,slots))

def reserve(registry,revision,base,plans,*,capacity=None):
    """Commit test and review together. Recheck overlap under BEGIN IMMEDIATE."""
    with registry.pool.transaction() as c:
        taken=set(occupied(c,revision,base))
        if capacity is not None:
            capacity.update(disk_budget(c,len(plans)))
            plans=plans[:capacity['admitted']]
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

def frontier(*,apply=False,width=25,groups=1,linux=True,topics=(),revision=None,workers=None):
    registry=Registry()
    rev=revision or git(N,'rev-parse','HEAD')
    rows=catalog(sha=rev)
    with snapshot(registry.db) as c:owners=occupied(c,rev,BASE)
    summary=choose(rows,owners,width=width,groups=groups,linux=linux,topics=topics)
    plans=list(pairs(rev,BASE,summary,workers=workers))
    summary.update(revision=rev,base=BASE,added=[])
    if not apply or not plans:return summary
    with ExitStack() as stack:
        for name in sorted(p.name for pair in plans for p in pair):
            stack.enter_context(exclusive('definition-'+name))
            if has_workspace(I,name):raise Halt('unowned directory')
        for p,_ in plans:scoped(p)
        if git(N,'rev-parse','HEAD')!=rev or git(N,'status','--porcelain'):raise Halt('candidate moved')
        summary['capacity']={}
        summary['added']=reserve(registry,rev,BASE,plans,capacity=summary['capacity'])
        split=summary['capacity']['admitted']
        rest=summary['batches'][split:]
        summary['remaining'][:0]=[t for b in rest for t in b['topics']]
        summary['batches']=summary['batches'][:split]
    return summary


def local_batches(*, width, groups, workers, topics, linux):
    """Reconnect matching open pairs first. Leave assessments to independent review."""
    if workers is not None and (type(workers) is not int or not 1 <= workers <= LIMIT):
        raise ValueError(f'expected 1..{LIMIT} local workers')
    if not 1 <= groups <= 4 or not 1 <= width <= 100:
        raise ValueError('width 1..100, groups 1..4')
    registry = Registry()
    revision = git(N, 'rev-parse', 'HEAD')
    if git(N, 'status', '--porcelain'):
        raise Halt('local selection requires a clean working tree')
    pending = []
    reviews = []
    requested = set(topics)
    for key in registry.pending(local_only=True):
        if len(pending) == groups:
            break
        if not key.startswith('field-' + revision[:10] + '-'):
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
        pending.append(key)
        reviews.append(review.name)
    room = groups - len(pending)
    result = frontier(apply=bool(room), width=width, groups=room or 1, workers=workers,
                      topics=topics, linux=linux, revision=revision)
    if not room:
        result['remaining'][:0] = [t for b in result['batches'] for t in b['topics']]
        result['batches'] = []
    if git(N, 'rev-parse', 'HEAD') != revision or git(N, 'status', '--porcelain'):
        raise Halt('candidate moved before dispatch')
    result.update(resuming=pending, fields=pending + result['added'][::2],
                  reviews=reviews + result['added'][1::2])
    return result
