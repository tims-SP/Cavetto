"""Warm only immutable master/worker plans, never production evidence or model work."""
import sqlite3,time
from graph import Halt,I,LIMIT
from ledger import snapshot
from workshop import exclusive

def single_development(registry, requested):
    """Only offer the spare thread to an explicitly named implementation."""
    if len(requested) != 1:
        return
    try:
        plan = registry.load(requested[0])
    except (Halt, KeyError, ValueError, TypeError, sqlite3.Error):
        return  # Ordinary checkout still diagnoses invalid registrations.
    if plan.mode == 'develop' and not plan.after:
        # An existing seat is a scheduling hint only. The loader still verifies
        # both reports under the source lock and rebuilds any invalid output.
        if any((I/'plans'/(plan.name+'-'+seat)/'scope').is_file() for seat in ('master', 'worker')):
            return
        return plan.name


def shared_triage(initial,requested):
    """Order hint for exactly one fresh automatic group sharing a checkout."""
    if not initial or len(initial.get('batches',()))!=1:return
    batch=initial['batches'][0]
    proposal,triage=initial.get('proposals'),initial.get('triage')
    if not proposal or not triage:return
    if any(o.get('resuming') is not False or o.get('field')!=batch.get('field')
           for o in (proposal,triage)):return
    # Each passed case will need one assessment. Even challenging every
    # triage topic creates at most two jobs per topic.
    cases,topics=batch.get('cases'),triage.get('topics')
    if type(cases)!=int or cases<2*LIMIT:return
    if not isinstance(topics,(list,tuple)) or not 0<2*len(topics)<=LIMIT:return
    names=[batch.get('field'),batch.get('assessment'),proposal.get('name'),triage.get('name')]
    if requested==initial.get('names')==initial.get('added')==names:return triage['name']

def independent_pair(registry,initial,requested):
    """Find a fresh pair whose checkout lock is independent of the sole observer."""
    if not initial or len(initial.get('batches',()))!=2:return
    if not requested==initial.get('names')==initial.get('added'):return
    try:
        with snapshot(registry.db) as c:
            plans=[registry.registered(c,key) for key in requested]
    except (Halt,ValueError,TypeError,sqlite3.Error):
        # Ordering hints cannot replace normal checkout and its error reporting.
        return
    if {p.revision for p in plans}!={initial.get('revision')} or len({p.base for p in plans})!=1:return
    fields={p.name for p in plans if p.mode=='test' and p.workers==LIMIT and not p.after}
    reviews={p.after[0]:p.name for p in plans if p.mode=='assess'}
    observers=[p for p in plans if p.mode in ('proposals','routes')]
    if len(fields)!=2 or reviews.keys()!=fields or len(observers)!=1:return
    observer=observers[0]
    if observer.observation not in fields:return
    if set(requested)!=fields|set(reviews.values())|{observer.name}:return
    other,=fields-{observer.observation}
    return observer.name,fields,(reviews[other],other)

def paired_preflight(registry, initial, requested, *, attached=()):
    hints=paired_hints(registry,initial,requested,attached=attached)
    return hints and hints[0]

def paired_hints(registry, initial, requested, *, attached=()):
    """Only a full proposal wave may reserve both threads. Warmups use one."""
    if not isinstance(initial,dict) or len(requested)!=6 or len(set(requested))!=6:return
    if not requested==initial.get('names')==initial.get('added'):return
    if initial.get('resuming') or initial.get('pending_reviews'):return
    if not isinstance(initial.get('batches'),(tuple,list)) or len(initial['batches'])!=2:return
    try:
        with snapshot(registry.db) as c:
            plans=[registry.registered(c,key) for key in requested]
            # Admission and each reservation can be separated by a long checkout.
            # Only the runs already attached here may have started, and must remain open.
            runs={}
            if c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone():
                runs={name:(state,revision,base) for name,state,revision,base in c.execute(
                    'SELECT name,state,revision,base FROM flow_run WHERE name IN (?,?,?,?,?,?)',requested)}
            if runs!=dict.fromkeys(attached,('open',initial['revision'],initial['base'])):return
        a,first,b,second,large,small=plans
        if any(p.revision!=initial['revision'] or p.base!=initial['base'] for p in plans):return
        for batch,field,review in zip(initial['batches'],(a,b),(first,second)):
            if field.mode!='test' or field.after or not field.workers or field.workers!=initial['field_workers']:return
            if review.mode!='assess' or tuple(review.after)!=(field.name,):return
            if (batch['field'],batch['assessment'])!=(field.name,review.name):return
        if {large.observation,small.observation}!={a.name,b.name}:return
        if large.mode!='proposals' or small.mode!='routes' or not 0<2*len(small.topics)<=LIMIT//2:return
        for key,p in (('proposals',large),('triage',small)):
            row=initial[key]
            if row['resuming'] is not False or row['name']!=p.name or row['field']!=p.observation:return
            if sorted(row['topics'])!=list(p.topics):return
    except (Halt,KeyError,ValueError,TypeError,sqlite3.Error):
        return
    from proposals import bindings
    observers=(large.name,small.name) if len(bindings(large.topics))>=LIMIT else None
    return observers,{(first.name,a.name),(second.name,b.name)}

def terminal_gap(c, source):
    # A skipped local measure can still recover through Linux. Once it has
    # spawned a device or failure record, only an advisory may be possible.
    return c.execute("""SELECT 1 FROM flow_node n JOIN job j USING(id)
        WHERE n.run=? AND j.role IN ('device','outcome') LIMIT 1""", (source,)).fetchone()

def prefer_second(c,first,second,comparison=None):
    """Swap only when a larger review has fewer measures left, at no lower risk."""
    counts={r['name']:r for r in c.execute("""
        SELECT u.name,u.revision,u.base,count(*) AS total,sum(j.state!='done') AS pending,max(n.risk) AS risk
        FROM flow_run u JOIN flow_node n ON n.run=u.name JOIN job j USING(id)
        WHERE u.name IN (?,?) AND j.role='measure' GROUP BY u.name""",(first,second))}
    if len(counts)!=2:return False
    a,b=counts[first],counts[second]
    if a['revision']!=b['revision'] or a['base']!=b['base']:return False
    if comparison is not None:
        # Keep the original review-name order, independent of SQL and declaration order.
        for row in (a,b):
            comparison[row['name']]={k:row[k] for k in ('total','pending','risk')}
    return b['risk']>=a['risk'] and b['total']>a['total'] and 0<b['pending']<a['pending']

def select(registry,requested,attached,blocked,attempted,discover=False,*,fresh=None,comparison=None):
    candidates={k:next(iter(v)) for k,v in blocked.items() if k not in attempted and (discover or k in requested)
                and len(v)==1 and 'pending' in v.values() and next(iter(v)) in attached}
    if not candidates:return []
    with snapshot(registry.db) as c:
        # No warming of previously started, suspended, superseded or failed work.
        options={r[0] for r in c.execute("""SELECT p.name FROM flow_plan p
             JOIN flow_edge e ON e.child=p.name JOIN flow_run u ON u.name=e.source
             LEFT JOIN flow_run a ON a.name=p.name
             WHERE u.state='open' AND a.name IS NULL AND json_extract(p.spec,'$.mode')='assess'
             AND NOT EXISTS (SELECT 1 FROM flow_node n JOIN job j USING(id)
                    WHERE n.run=u.name AND j.state='blocked')
             AND EXISTS (SELECT 1 FROM flow_node n JOIN job j USING(id)
                    WHERE n.run=u.name AND j.state IN ('ready','waiting','running'))""")}
        choices=[(k,candidates[k]) for k in sorted(options.intersection(candidates))
                 if not terminal_gap(c,candidates[k])]
        if (len(choices)==2 and not discover and fresh==set(choices)
                and prefer_second(c,choices[0][1],choices[1][1],comparison)):
            choices.reverse()
        return choices

def prepare(registry,name,parent_name):
    from field_intake import make
    from assessment_gate import prepare as warm
    from graph import identity,requirements
    start=time.time()
    with exclusive('definition-'+name):
        parent=registry.load(parent_name)
        p=make(name,parent)
        with snapshot(registry.db) as c:
            row=c.execute('SELECT spec,stamp FROM flow_plan WHERE name=?',(name,)).fetchone()
            if not row or tuple(row)!=(p.record(),identity(p.record())):raise Halt('unverified assessment contract')
            registry.check_edges(c,p)
            if requirements(c,name)!={parent_name:'pending'}:return 'deferred'
            if terminal_gap(c,parent_name):return 'deferred'
            if c.execute('SELECT 1 FROM flow_run WHERE name=?',(name,)).fetchone():return 'deferred'
        warm(p,parent)
        # Actual evidence verification and the dependency gate are only in Station.build.
        return dict(seconds=round(time.time()-start,3),prepared_at=time.time())
