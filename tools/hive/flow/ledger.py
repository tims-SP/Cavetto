"""Read-only project and lease view, with explicit distinction between checks and product state."""
from collections import Counter,defaultdict
from contextlib import contextmanager
import json,os,sqlite3,time,sys,re,math
from pathlib import Path
from graph import I,label,encode,Spec,rank,topo
from ready import open_queue
import admission_log
from capacity import WINDOW,LIMIT,ADAPTIVE_MAX,current as admission_limit
from agents import N,digest,git
from investigate import BASE

DB=I/'dispatch.db'
sys.path.insert(0,str(I.parent/'phase2'))
from intake import intake

@contextmanager
def snapshot(db=DB,*,detached=False):
    c=open_queue(Path(db).resolve().as_uri()+'?mode=ro',uri=True)
    try:
        if detached:
            # Rendering and walking receipts can take seconds under native
            # build load. Keep them out of the queue's journal read lock.
            source=c
            c=sqlite3.connect(':memory:')
            try:source.backup(c)
            finally:source.close()
        c.row_factory=sqlite3.Row
        c.execute('BEGIN')
        yield c
    finally:c.close()

def allowed_path(rel):
    return _allowed_path(rel, I.resolve())

def _allowed_path(rel, root):
    if not isinstance(rel,str) or not re.fullmatch('[a-zA-Z0-9_.-]+(/[a-zA-Z0-9_.-]+)+',rel):return None
    p=I/rel
    if not p.resolve().is_relative_to(root) or p.is_symlink():return None
    return p

def proof_listing():
    # Only share work within one read-only projection. Publication takes a
    # fresh view and verification always checks the file at the point of use.
    root=I.resolve()
    seen={}
    def visible(rel):
        if not isinstance(rel,str):return False
        if rel not in seen:seen[rel]=_allowed_path(rel,root) is not None
        return seen[rel]
    return visible

def links(obj):
    if isinstance(obj,dict):
        if set(obj)=={'path','sha256'}:yield obj
        if 'receipt' in obj and 'sha256' in obj and isinstance(obj['receipt'],str):
            yield dict(path=obj['receipt'],sha256=obj['sha256'])
        for v in obj.values():yield from links(v)
    if isinstance(obj,list):
        for v in obj:yield from links(v)

def check_links(records):
    seen={}
    for row in records:
        for obj in links(row):
            p=allowed_path(obj['path'])
            if not p:seen['(invalid path)']='invalid'
            elif not p.is_file():seen[obj['path']]='missing'
            elif digest(p.read_bytes())!=obj['sha256']:seen[obj['path']]='changed'
            else:seen.setdefault(obj['path'],'verified')
    return seen

def valid_time(value):
    return type(value) is int or (type(value) is float and math.isfinite(value))

def recorded_calls(usage,start,stop,*,scopes=None):
    from codex_session import PROVIDER,token_counts
    from engine import unique_object
    path=Path(usage)
    if not path.is_file() or path.is_symlink():return
    with path.open('rb') as f:
        for line in f:
            try:
                item=json.loads(line,object_pairs_hook=unique_object)
                begin,end,slot=item['begin'],item['end'],item['slot']
                outcome=item.get('outcome','unclassified')
                if not valid_time(begin) or not valid_time(end) or not start<=begin<=end<=stop:continue
                if type(slot) is not int or slot<0 or not isinstance(outcome,str):continue
                if scopes is not None and item.get('flow_scope') not in scopes:continue
                # None excludes a call from this meter. An empty dict denotes missing counts.
                tokens=None
                if item.get('provider')==PROVIDER:
                    # A shared pause can return before the CLI is invoked at all.
                    if outcome not in ('deferred','paused') or 'tokens' in item:
                        tokens={}
                        if outcome in ('json','invalid','error'):
                            tokens=token_counts(item.get('tokens')) or {}
                if end>=begin+.20 or tokens is not None:
                    yield begin,end,slot,outcome,item.get('model'),tokens
            except (ValueError,KeyError,TypeError,OverflowError,RecursionError):continue

def timing(usage,start=0,*,model=None):
    return call_stats(recorded_calls(usage,start,math.inf),model)

def duration_stats(intervals):
    """Nearest-rank percentiles on the same recorded durations as the total."""
    ordered = sorted(intervals)
    def pct(q):
        return round(ordered[math.ceil(len(ordered)*q)-1],1) if ordered else 0
    return dict(p50=pct(.5),p95=pct(.95),longest=pct(1))

class _CallStats:
    """One scope in the shared sweep of completed local calls."""
    def __init__(self):
        self.intervals=[]
        self.slots=set()
        self.outcomes=Counter()
        self.usage=Counter()
        self.measured=self.missing=0
        self.first=self.last=None
        self.active=self.peak=0
        self.busy=self.area=self.peak_time=0
        self.idle=self.longest_gap=0

    def record(self,slot,outcome,tokens,duration):
        if tokens:
            self.usage.update(tokens)
            self.measured+=1
        elif tokens is not None:self.missing+=1
        if duration is not None:
            self.intervals.append(duration)
            self.outcomes[outcome]+=1
            self.slots.add(slot)

    def edge(self,t,delta):
        # Charge [last,t) at its old occupancy. At equal times all ends
        # precede starts, so a handoff cannot inflate the peak.
        if self.first is None:self.first=t
        elif self.active:
            elapsed=t-self.last
            self.busy+=elapsed
            self.area+=elapsed*self.active
            if self.active==self.peak:self.peak_time+=elapsed
        else:
            gap=t-self.last
            self.idle+=gap
            self.longest_gap=max(self.longest_gap,gap)
        self.last=t
        self.active+=delta
        if self.active>self.peak:
            self.peak=self.active
            self.peak_time=0

    def result(self):
        if self.measured:self.usage['total_tokens']=self.usage['input_tokens']+self.usage['output_tokens']
        window=self.last-self.first if self.first is not None else None
        return dict(peak=self.peak,calls=len(self.intervals),**duration_stats(self.intervals),
                    slots=len(self.slots),outcomes=dict(self.outcomes),window_seconds=window,
                    busy_seconds=self.busy if window else None,idle_seconds=self.idle if window else None,
                    longest_gap_seconds=self.longest_gap if window else None,
                    busy_percent=100*min(1,self.busy/window) if window else None,
                    mean_active=self.area/window if window else None,
                    peak_seconds=self.peak_time if window else None,
                    codex_tokens=dict(measured=self.measured,missing=self.missing,
                                      totals=dict(self.usage) if self.measured else None))


def _call_stats(calls,models,*,codex_only=False,observe=None):
    stats=[_CallStats() for _ in models]
    events=[]
    for begin,end,slot,outcome,tag,tokens in calls:
        if codex_only and tokens is None:continue
        targets=tuple(i for i,model in enumerate(models) if model is None or tag==model)
        if not targets:continue
        # The timing floor does not apply to known token usage.
        duration=end-begin if end>begin and end>=begin+.20 else None
        for i in targets:stats[i].record(slot,outcome,tokens,duration)
        if duration is None:continue
        events.extend(((begin,1,targets),(end,-1,targets)))
        if observe is not None:observe((begin,duration))
    events.sort()
    for t,delta,targets in events:
        for i in targets:stats[i].edge(t,delta)
    return tuple(item.result() for item in stats)


def call_stats(calls,model=None,*,codex_only=False,observe=None):
    return _call_stats(calls,(model,),codex_only=codex_only,observe=observe)[0]

# Classify the registered job, never a model label, task name or suggested action.
LEASE_ROLES={
    'development':{'develop','implement','candidate','assemble','write'},
    'verification':{'measure','linux','test','test-run','host','trial','exercise','control','contrast',
                    'observe','compare','fail','audit','node','app','unit','regression','mac','desktop',
                    'browser','window','native','compiled','controls','types','contract','boundaries',
                    'source','installed','catalog','package','launch','public','intents','clock','opfs',
                    'indexeddb','captured','format'},
    'review':{'assess','refute','review','challenge','audit-part','counter','evaluate','journey','verify','map'},
}

def lease_state(until,now):
    if not valid_time(until):return 'unconfirmed'
    return 'running' if until>now else 'expired'

def lease_activity(c,now):
    """One global sample, including held leases outside the selected Flow runs."""
    counts=dict.fromkeys((*LEASE_ROLES,'other'),0)
    remote=expired=0
    for role,until,model in c.execute("""
            SELECT j.role,j.until_time,r.id IS NOT NULL FROM job j
            LEFT JOIN flow_remote r USING(id) WHERE j.state='running'"""):
        state=lease_state(until,now)
        if state=='expired':expired+=1
        if state!='running':continue
        category=next((k for k,roles in LEASE_ROLES.items() if role in roles),'other')
        counts[category]+=1
        remote+=model
    return counts,remote,expired

def lease_history(c,*,observe=None,tagged=False,has_runs=True):
    """Replay committed transitions once, including non-flow jobs in the shared peak."""
    active={}
    counts,peaks=Counter(),Counter()
    peak=0
    models=set() if tagged else None
    marker='k.remote' if tagged else 'NULL'
    join='LEFT JOIN flow_lease_kind k ON k.event_row=e.rowid AND k.at=e.at' if tagged else ''
    run_name='n.run' if has_runs else 'NULL'
    runs='LEFT JOIN flow_node n USING(id)' if has_runs else ''
    # Events in one transaction can share a timestamp. A paused run keeps its
    # leases until finish or expiry, which the queue records as job transitions.
    for key,run,attempt,state,at,remote in c.execute(f"""
            SELECT e.id,{run_name},e.attempt,e.state,e.at,{marker} FROM event e
            {runs} {join} ORDER BY e.rowid"""):
        # The holders before this transition occupied the preceding interval.
        if observe is not None:
            args=key,attempt,state,at,len(active)
            if tagged:args+=(len(models) if models is not None else None,)
            observe(*args)
        if state=='running':
            held=key in active
            if models is not None and (not held or active[key]!=attempt):
                # An unmarked claim invalidates only the split, never the total.
                if remote not in (0,1):models=None
                elif remote:models.add(key)
                else:models.discard(key)
            active[key]=attempt
            if held:continue
            peak=max(peak,len(active))
            if run is not None:
                counts[run]+=1
                peaks[run]=max(peaks[run],counts[run])
        elif key in active and active[key]==attempt:
            del active[key]
            if models is not None:models.discard(key)
            if run is not None:counts[run]-=1
    return peak,peaks

def risk(task):
    severity=5 if task['status']=='验收失败' or task['id'] in {
        'M1-SAVE','M1-RECOVERY','M1-INSTALL','M5-REPAIR','M5-CATALOG'} else max(1,4-task['effective'])
    return severity

def catalog(repo=N,sha=None):
    return _read_catalog(repo,sha)[0]

def _read_catalog(repo,sha):
    sha=sha or git(repo,'rev-parse','HEAD')
    if not re.fullmatch('[0-9a-f]{40}',sha):raise ValueError('use a pinned revision')
    raw=json.loads(git(repo,'show',sha+':docs/product/catalog.json'))
    index={r['id']:r for r in raw['delivery']['tasks']}
    info=intake(raw,{'asof':None,'items':[]})
    tasks=info['pending']
    ids={r['id'] for r in tasks}
    deps={k:[dep for dep in v['dependencies'] if dep in ids] for k,v in index.items() if k in ids}
    order=topo(deps)
    path=dict.fromkeys(order,0)
    for key in reversed(order):
        for dep in deps[key]:
            path[dep]=max(path[dep],path[key]+1)
    for item in tasks:
        key=item['id']
        meta=index[key]
        waits=item['blocked_by']
        kind='dependencies' if waits else 'environment' if item['status']=='已阻塞' else 'ready'
        unlocked=[k for k,d in deps.items() if d==[key]]
        priority=risk(item)
        item.update(ready=kind,risk=priority,unlocks=unlocked,critical=path[key],requires=deps[key],
                    acceptance=meta['acceptance'],scope=meta['feature'],platforms=meta['platforms'],
                    contract=meta['requirement'],decisions=meta.get('decisions',[]))
    tasks.sort(key=lambda v:(v['ready']!='ready',-v['risk'],-len(v['unlocks']),-v['critical'],-v['downstream'],v['id']))
    return tasks,sha,index,raw['features']

def catalog_progress(revision, *, since=None):
    """Compare pinned product catalogs independently of batch coverage and replies."""
    pending, _, index, _ = _read_catalog(N, revision)
    result = dict(total=len(index), verified=len(index)-len(pending), pending=len(pending),
                  by_readiness=dict(Counter(row['ready'] for row in pending)))
    if since is not None:
        prior, _, old, _ = _read_catalog(N, since)
        before = {row['id'] for row in prior}
        after = {row['id'] for row in pending}
        # Only a task present at both revisions can change verification status.
        result['changes'] = dict(since=since, newly_verified=sorted((before & index.keys()) - after),
                                 reopened=sorted((after & old.keys()) - before),
                                 added=sorted(index.keys() - old.keys()),
                                 removed=sorted(old.keys() - index.keys()))
    return result

def task_changes(repo,since,revision):
    """Compare full declarations too. The ranked view omits evidence and limits."""
    prior,_,old,_=_read_catalog(repo,since)
    _,_,current,_=_read_catalog(repo,revision)
    return prior,{key for key,task in current.items() if old.get(key)!=task}

def implementation_workload(counts):
    """Distinguish the selected implementation groups from their catalog tasks."""
    return dict(groups=sum(counts.values()), tasks=len(counts),
                by_task={key: dict(groups=counts[key]) for key in sorted(counts)})


def batch_plan(*,ready=False,since=None,prior=()):
    """Project a single pinned plan, without changing the catalog rows used by execution."""
    from field_suite import CASES
    tasks,revision,index,features=_read_catalog(N,None)
    from development import ready_topics, available, select_inputs
    units=defaultdict(dict)
    outside=defaultdict(list)
    groups,issues=available(revision,tasks) if ready_topics(tasks) else ({},{})
    eligible={owner for owner,_,_ in groups.values()}
    unchanged,reasons={},{}
    selected=select_inputs(groups,revision,tasks,since,prior,unchanged=unchanged,reasons=reasons)
    for unit,(owner,goal,files) in selected.items():
        units[owner][unit]=dict(goal=goal,paths=files)
    by_feature={f['id']:f for f in features}
    topics={t['id'] for t in tasks if not ready or t['ready']=='ready'}
    # Registration is not a result or a platform check. Only advertise a
    # registered case if the pinned tree actually contains its source.
    paths=sorted({path for owner,_,path in CASES.values() if owner in topics})
    tracked=set(git(N,'ls-tree','-r','--name-only',revision,'--',*paths).splitlines()) if paths else set()
    registered=defaultdict(list)
    for case,(owner,_,path) in sorted(CASES.items()):
        if owner in topics and path in tracked:
            registered[owner].append(case)

    kinds={'验收失败':'diagnose','待验证':'verify','待分析':'analyze'}
    groups={}
    # The first ranked member orders the batch. Keep the individual ranks
    # so an interleaved feature never appears to have gained priority.
    for order,t in enumerate(tasks,1):
        key=t['id']
        if key not in topics:continue
        f=by_feature[t['feature']]
        work=kinds.get(t['status'],'implement')
        environment=t['status']=='已阻塞'
        group=(t['feature'],work,t['risk'],t['ready'],environment,tuple(t['blocked_by']))
        if group not in groups:
            groups[group]=dict(feature=f['id'],title=f['title'],domain=f['domain'],contracts=f['contracts'],
                               spec_path=f.get('spec_path'),work=work,risk=t['risk'],ready=t['ready'],
                               environment=environment,blocked_by=t['blocked_by'],
                               implementation={},implementation_issues={},regressions={},missing_regressions=[],tasks=[])
        batch=groups[group]
        meta=index[key]
        batch['tasks'].append(dict(t,rank=order,source=meta['source'],value=meta['value'],limits=meta['limits'],
                                   dependencies=meta['dependencies']))
        # Classify owners, not groups. A partly filtered task is still in the workload.
        if key in units:
            batch['implementation'][key]=units[key]
        elif t['ready']!='ready':
            outside[t['ready']].append(key)
        elif work!='implement':
            outside[work].append(key)
        elif key in issues:
            outside['invalid_scope'].append(key)
        elif key in eligible:
            outside['unchanged'].append(key)
        else:
            outside['unregistered'].append(key)
        if key in issues:batch['implementation_issues'][key]=issues[key]
        if key in registered:batch['regressions'][key]=registered[key]
        else:batch['missing_regressions'].append(key)
    workload=implementation_workload({key:len(values) for key,values in units.items() if key in topics})
    result=dict(revision=revision,task_count=len(topics),batches=list(groups.values()),workload=workload)
    if since is not None:result['since']=since
    if outside:result['outside_workload']=dict(outside)
    if prior:result.update(unchanged=unchanged,selection_reasons=reasons)
    return result

def evidence(c,key):
    item=c.execute("""SELECT n.*,r.revision,r.base,j.result,j.state,j.attempt,j.role,b.attempts
                        FROM flow_node n JOIN job j USING(id) JOIN flow_run r ON n.run=r.name
                        JOIN budget b ON j.id=b.id WHERE n.id=?""",(key,)).fetchone()
    if not item:raise ValueError('unknown task')
    data=dict(item)
    for k in ('definition','result','resources'):data[k]=json.loads(data[k]) if data[k] else None
    data['events']=[dict(r) for r in c.execute("SELECT at,state,attempt,note FROM event WHERE id=? ORDER BY rowid",(key,))]
    return data

def nodes(c,run):
    r=c.execute("SELECT * FROM flow_run WHERE name=?",(run,)).fetchone()
    if not r:raise ValueError('unknown run')
    rows=[dict(x) for x in c.execute("""SELECT n.id,n.parent,n.definition,n.resources,n.risk,n.due,n.created,
                     n.rowid AS ordinal,j.role,j.state,j.result,j.attempt,j.until_time,b.attempts
              FROM flow_node n JOIN job j USING(id) JOIN budget b USING(id) WHERE n.run=? ORDER BY n.rowid""",(run,))]
    by_id={x['id']:x for x in rows}
    edges={}
    visible=proof_listing()
    for x in rows:
        desc=json.loads(x.pop('definition'))
        params=desc.pop('params')
        base=x['parent']+'/' if x['parent'] else run+':'
        edges[x['id']]=[base+k for k in desc['after']]
        if x['parent']:edges[x['parent']].append(x['id'])
        x['resources']=json.loads(x['resources'])
        x['topic']=params.get('task',params.get('case',params.get('key',params.get('track',params.get('group','')))))
        x['scope']=params.get('scope',params.get('path',''))
        answer=json.loads(x.pop('result') or '{}')
        if not isinstance(answer,dict):answer={}
        x['verdict']=answer.get('verdict')
        x['platform']=answer.get('platform')
        x['requires']=answer.get('needs')
        x['tests']=answer.get('tests')
        if 'skips' in answer:x['skips']=answer['skips']
        if x['platform']=='linux' and answer.get('extra') and answer.get('case')=='linux_desktop_packages':
            x['supplemental_passes']=int(answer.get('skips')==0 and answer.get('verdict')=='passed')
        if x['role']=='aggregate' and 'counts' in answer:
            x['outcome']={k:answer[k] for k in ('counts','skipped','failed','verifications','recovered','controls','candidates') if k in answer}
        if x['role']=='handoff':
            x['outcome']=dict(commit=answer.get('local'),pending=answer.get('pending'),merged=False)
        opinion=answer.get('opinion',answer.get('review',{}))
        x['decision']=opinion.get('decision',opinion.get('verdict',answer.get('verdict',''))) if isinstance(opinion,dict) else ''
        x['goal']=answer.get('goal',answer.get('task',x['topic']))
        x['notes']=str(answer.get('stop',answer.get('reason','')))[:210]
        x['proofs']=list(dict.fromkeys(d['path'] for d in links(answer) if visible(d['path'])))
        if x['state']=='blocked':
            event=c.execute("SELECT note FROM event WHERE id=? AND state='blocked' ORDER BY rowid DESC LIMIT 1",(x['id'],)).fetchone()
            if event and (not x['notes'] or 'blocked prerequisite' in event[0]):
                x['notes']=event[0][:210]
        if x['state']=='running':
            if not valid_time(x['until_time']):x['until_time']=None
            t=c.execute("SELECT max(at) FROM event WHERE id=? AND state='running'",(x['id'],)).fetchone()
            x['started']=t[0]
        x['commit']=answer.get('local')
        x['pending']=answer.get('pending')
    order=topo(edges)
    from graph import unlock_count
    priority=rank(by_id,edges,order,time.time(),unlock_count(c,run))
    for x in rows:
        key=x['id']
        x['after']=edges[key]
        x['wait']=[p for p in edges[key] if by_id[p]['state']!='done']
        value=priority(key)
        x['unlocks']=-value[1];x['path']=-value[2]
    data=dict(r)
    counts=dict(Counter(x['state'] for x in rows))
    outcome=next((x['outcome'] for x in rows if 'outcome' in x and x['state']=='done'),{})
    repair=sum(1 for x in rows if x['role']=='audit-part' and x['decision']=='repair')
    if r['state']!='open':stage=r['state']
    elif any(counts.get(s,0) for s in ('ready','running','waiting')):stage='active'
    elif counts.get('blocked'):stage='blocked'
    elif outcome.get('failed'):stage='failed'
    elif repair:stage='review'
    elif outcome.get('skipped'):stage='incomplete'
    else:stage='done'
    if stage=='incomplete':
        from rechecks import replacement
        item=c.execute("SELECT result FROM job JOIN flow_node USING(id) WHERE run=? AND role='aggregate'",(run,)).fetchone()
        if item:data['supplement']=replacement(c,run,json.loads(item[0] or '{}'))
    extra=sum(x.get('supplemental_passes',0) for x in rows if x['state']=='done')
    if outcome and extra:outcome['supplemental_passes']=extra
    data.update(counts=counts,nodes=rows,stage=stage,outcome=outcome,review_changes=repair)
    return data

def declared_revisions(c, barriers):
    """Bind an unstarted dependency to its verified plan, never to a name prefix."""
    if not barriers or not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_plan'").fetchone():
        return {}
    from graph import identity
    from station import Plan, Registry
    relevant = set(barriers).union(*barriers.values())
    verified = {}
    for name, spec, stamp in c.execute('SELECT name,spec,stamp FROM flow_plan'):
        if name not in relevant or identity(spec) != stamp:
            continue
        try:
            plan = Plan(**json.loads(spec))
            if plan.name != name or plan.record() != spec:
                continue
            Registry.check_edges(c, plan)
        except (ValueError, TypeError, KeyError):
            continue
        verified[name] = plan.revision
    return verified

def unstarted_proposals(c):
    """A proposal observes a checkout without a dependency edge or a run during setup."""
    from station import Registry
    if c.execute("""SELECT count(*) FROM sqlite_master WHERE type='table'
                 AND name IN ('flow_plan','flow_edge','flow_run')""").fetchone()[0] != 3:
        return {}
    result = {}
    for name, in c.execute("""SELECT p.name FROM flow_plan p LEFT JOIN flow_run r USING(name)
                            WHERE r.name IS NULL ORDER BY p.name"""):
        try:
            plan = Registry.registered(c, name)
            if plan.mode != 'proposals' or plan.base != BASE:
                continue
            parent = Registry.registered(c, plan.observation)
            if (parent.mode, parent.revision, parent.base) != ('test', plan.revision, plan.base):
                continue
            run = c.execute('SELECT revision,base FROM flow_run WHERE name=?', (parent.name,)).fetchone()
            if run and tuple(run) != (parent.revision, parent.base):
                continue
        except (ValueError, TypeError, KeyError):
            continue
        result[name] = dict(revision=plan.revision, field=parent.name, topics=plan.topics)
    return result

def unstarted_development(c, run=None):
    """Preflight may stop between a sealed declaration and the first node."""
    from station import Registry
    if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_plan'").fetchone():
        return {}
    sql = """SELECT p.name, r.revision, r.base, r.state FROM flow_plan p LEFT JOIN flow_run r USING(name)
             WHERE NOT EXISTS (SELECT 1 FROM flow_node n WHERE n.run=p.name)
               AND (? IS NULL OR p.name=?) ORDER BY p.name"""
    if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_node'").fetchone():
        sql="SELECT name,NULL,NULL,NULL FROM flow_plan WHERE (? IS NULL OR name=?) ORDER BY name"
    result = {}
    for name, revision, base, state in c.execute(sql, (run,run)):
        try:
            plan = Registry.registered(c, name)
        except (ValueError, TypeError, KeyError):
            continue
        if plan.mode != 'develop' or plan.base != BASE:
            continue
        if revision is not None and (revision,base,state) != (plan.revision,plan.base,'open'):
            continue
        result[name] = dict(revision=plan.revision, topics=plan.topics)
        if plan.since is not None:result[name]['since']=plan.since
        if plan.cases:result[name]['cases']=plan.cases
    return result


def report(db=DB,run=None,*,include_catalog=True):
    from model_session import provider
    with snapshot(db,detached=True) as c:
        now=time.time()
        active_by_role,remote,expired=lease_activity(c,now)
        target=admission_limit(c,now)
        has_runs=c.execute("SELECT count(*) FROM sqlite_master WHERE type='table' "
                           "AND name IN ('flow_run','flow_node')").fetchone()[0]==2
        names=[run] if run else []
        if has_runs and not run:
            names=[x[0] for x in c.execute("SELECT name FROM flow_run r WHERE EXISTS (SELECT 1 FROM flow_node n WHERE n.run=r.name) ORDER BY created DESC")]
        development=unstarted_development(c,run)
        if run and not has_runs and run not in development:raise ValueError('unknown run')
        groups=[nodes(c,n) for n in names if n not in development]
        admission_log.attach(c,(node for group in groups for node in group['nodes']))
        ordinary=[] if run else admission_log.ordinary_jobs(c,has_runs)
        lease_peak,peaks=lease_history(c,has_runs=has_runs)
        for group in groups:group['lease_peak']=peaks[group['name']]
        from graph import requirements
        barriers={}
        if c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_edge'").fetchone():
            for name, in c.execute('SELECT DISTINCT child FROM flow_edge ORDER BY child'):
                waits=requirements(c,name)
                if waits and (not run or name==run or run in waits):barriers[name]=waits
        declarations=declared_revisions(c,barriers)
        proposals={} if run else unstarted_proposals(c)
        tasks=[n for r in groups for n in r['nodes']]
        total=dict(Counter(x['state'] for x in tasks))
        busy=[dict(r) for r in c.execute("SELECT resource,id FROM writer ORDER BY resource")]
        first=c.execute("SELECT min(at) FROM event WHERE id LIKE 'flowintake-%'").fetchone()[0]
    # Both populations share one read and one chronological sweep.
    calls=recorded_calls(I/'usage.jsonl',first or 0,now)
    all_timing,model_timing=_call_stats(calls,(None,provider.MODEL))
    window=WINDOW.status()
    window['probing']=bool(window.pop('probe',None))
    window.update(name=provider.PROVIDER,model=provider.MODEL,leases=remote,
                  timing=model_timing)
    # The service does not expose a per-request concurrency counter. Completed
    # command intervals and SQLite leases are deliberately separate metrics.
    result=dict(now=now,base=BASE,revision=git(N,'rev-parse','HEAD'),limit=target,base_limit=LIMIT,adaptive_max=ADAPTIVE_MAX,active=sum(active_by_role.values()),
                active_by_role=active_by_role,expired=expired,
                lease_peak=lease_peak,provider=window,resources=busy,counts=total,groups=groups,barriers=barriers,
                declarations=declarations,unstarted_proposals=proposals,
                unstarted_development=development,ordinary=ordinary,timing=all_timing)
    if run:result['selected_run']=run
    result['dispatch']=admission_log.summary(result)
    if include_catalog:result['catalog']=catalog(sha=result['revision'])
    return result

def transition(db,name,verb):
    from ready import Pool
    allowed={'pause':(('open',),'paused'),'resume':(('paused',),'open'),'supersede':(('paused','open'),'stale')}
    before,after=allowed[verb]
    p=Pool(db,[])
    with p.transaction() as c:
        version=c.execute('SELECT state FROM flow_run WHERE name=?',(label(name),)).fetchone()
        if not version or version[0] not in before:raise ValueError('transition not allowed')
        c.execute("UPDATE flow_run SET state=? WHERE name=?",(after,name))
        if after=='stale':
            for job in c.execute("""SELECT j.id,j.attempt FROM job j JOIN flow_node n USING(id)
                       WHERE n.run=? AND j.state IN ('ready','waiting')""",(name,)).fetchall():
                c.execute("UPDATE job SET state='stale' WHERE id=?",(job[0],))
                p.mark(c,job[0],job[1],'stale','revision superseded')
    return after
