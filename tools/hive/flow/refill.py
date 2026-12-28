"""Prepare a bounded next suite while the current independent work is still running."""
import time
from graph import I,LIMIT,Halt,label
from capacity import current
from ledger import snapshot
from frontier import frontier,autonomous,checkout_mib,disk_budget,installed
from agents import git,N

def demand(c,revision,field,*peers,automatic=False):
    # Local suites have a long build phase. Start setup once at least half of the
    # measured cases settle, or when their remaining backlog is very small.
    # Never use this heuristic to open a dependency gate.
    names=(field,*peers)
    roles=('measure','assess','refute','assign','challenge','develop','review') if automatic else ('measure',)
    rows=list(c.execute(f"""SELECT r.state,r.revision,COUNT(*),
        SUM(j.state IN ('done','blocked')) FROM flow_run r JOIN flow_node n ON n.run=r.name
        JOIN job j USING(id) WHERE r.name IN ({','.join('?' for _ in names)})
        AND j.role IN ({','.join('?' for _ in roles)}) GROUP BY r.name""",(*names,*roles)))
    if not rows:return 'preparing'
    active=[(count,finished) for status,rev,count,finished in rows if status=='open' and rev==revision]
    if not active:return 'hold'
    # Keep the look-ahead window proportional to the shared, live vote.
    # Selection does not claim jobs or change the local checkout budget.
    slots=current(c,time.time()) if automatic else LIMIT
    if slots==0:return 'hold'
    if not any(done and (done*2>=count or count-done<=max(1,slots//3)) for count,done in active):
        return 'testing'
    backlog=c.execute("""SELECT count(*) FROM flow_node n JOIN job j USING(id)
        JOIN flow_run r ON n.run=r.name WHERE r.state='open' AND r.revision=?
        AND j.role IN ('assess','refute','design','assign','challenge','develop','review')
        AND j.state IN ('ready','running')""",(revision,)).fetchone()[0]
    if backlog>slots+max(1,slots//2):return 'enough'
    # Automatic selection accounts for each cold checkout at reservation.
    # An installed assessment or observer may need no extra checkout at all.
    return 'admit' if automatic or disk_budget(c,1)['admitted'] else 'storage'

def unserved_review(c,revision,attached):
    """A single detached review can be the entire backlog that blocks its return."""
    if c.execute("SELECT 1 FROM job WHERE state='running' LIMIT 1").fetchone():return
    if c.execute("SELECT 1 FROM flow_offer WHERE expires>? LIMIT 1",(time.time(),)).fetchone():return
    ready=[name for name, in c.execute("""SELECT DISTINCT n.run FROM flow_node n JOIN job j USING(id)
        JOIN flow_run r ON r.name=n.run WHERE r.state='open' AND r.revision=?
        AND j.state='ready' LIMIT 2""",(revision,))]
    if len(ready)==1 and ready[0] not in attached and ready[0].startswith('assess-'+revision[:10]+'-'):
        return ready[0]

def progress_sources(selection):
    """Track runnable owners, including a local sample behind a blocked review."""
    advisory=selection.get('advisory',{})
    sources=list(selection['fields'])
    sources.extend(advisory.get(name,{}).get('name',name) for name in selection['pending_reviews'])
    if selection.get('triage'):sources.append(selection['triage']['name'])
    if selection.get('proposals'):sources.append(selection['proposals']['name'])
    return tuple(sources)

def admission_state(c,revision,attached,blocked,budget):
    """Observe changes that can make a group runnable without a new checkout."""
    plans=c.execute("SELECT max(rowid) FROM flow_plan").fetchone()[0]
    rows=c.execute("""SELECT r.name,r.state,EXISTS(
        SELECT 1 FROM flow_node n JOIN job j USING(id) WHERE n.run=r.name
        AND j.state IN ('ready','waiting','running'))
        FROM flow_run r WHERE r.revision=? ORDER BY r.name""",(revision,))
    runs=tuple((name,state,pending,name.startswith('field-') and installed(I,name))
               for name,state,pending in rows)
    gates=tuple(sorted((name,tuple(sorted(deps.items()))) for name,deps in blocked.items()))
    return plans,runs,frozenset(attached),gates,budget.get('reserved_mib')

class Pipeline:
    def __init__(self,router,count,width,topics,selection=None,*,workers=None,automatic=False,triage=False,propose=False,
                 local_ready=False,cargo_first=False,paired_preflight=False):
        if type(count)!=int or not 1<=count<=3:raise ValueError('one to three additional groups')
        if workers is not None and (type(workers)!=int or not 1<=workers<=LIMIT):
            raise ValueError('invalid worker count')
        self.workers=workers
        self.router=router
        self.remaining=count
        self.width=width
        self.topics=tuple(topics)
        self.automatic=automatic
        self.local_ready=local_ready
        self.cargo_first=cargo_first
        self.paired_preflight=paired_preflight
        self.fresh_pair=()
        self.triage=triage
        self.propose=propose
        self.revision=None
        self.targets=()
        self.reports=[]
        self.status='awaiting'
        self.deferred=None
        self.consumed=0
        if selection:self.seed(selection)

    def seed(self,selection):
        self.fresh_pair=()
        self.deferred=None
        if self.automatic:
            self.targets=progress_sources(selection)
            if not self.targets:raise Halt('missing automatic selection')
            self.revision=selection['revision']
            self.status='preparing'
            return
        if not selection.get('added'):return
        field,review=selection['added']
        if not label(field).startswith('field-') or label(review)!='assess-'+field[6:]:
            raise Halt('expected one field and its assessment')
        self.revision=selection['revision']
        self.targets=(field,)
        self.status='preparing'
        if not selection['remaining']:self.remaining=0;self.status='covered'

    def stamp(self,registry,names,blocked):
        stamp=self.router.stamp(registry,names,blocked)
        if stamp is None or not self.remaining or not self.targets:return stamp
        with snapshot(registry.db) as c:
            budget=disk_budget(c,1)
            if self.automatic:
                # Capacity can change without any job completion.
                stamp=(stamp,current(c,time.time()))
            space=budget['free_mib']>=self.deferred[0] if self.deferred else bool(budget['admitted'])
            state=admission_state(c,self.revision,names,blocked,budget) if self.automatic and (
                self.deferred or self.status=='awaiting') else None
        return (stamp,self.targets,space,state) if state is not None else (stamp,self.targets,space)

    def run(self,registry,names,blocked,*,discover,local_only):
        children,errors=self.router.run(registry,names,blocked,discover=discover,local_only=local_only)
        if local_only or not self.remaining:return children,errors
        try:
            if self.router.after:
                pending=self.router.after.reports[self.consumed:]
                for report in pending:self.seed(report)
                self.consumed+=len(pending)
            eligible=[n for n in self.targets if n in names and n not in blocked]
            if not self.remaining or not eligible:
                self.deferred=None
                return children,errors
            attached=frozenset((*names,*children))
            waiting=False
            with snapshot(registry.db) as c:
                self.status=demand(c,self.revision,*eligible,automatic=self.automatic)
                reconnect=unserved_review(c,self.revision,attached) if self.automatic and self.status=='enough' else None
                if self.status!='admit' and not reconnect:
                    self.deferred=None
                    return children,errors
                if self.automatic and not reconnect:
                    budget=disk_budget(c,0)
                    state=admission_state(c,self.revision,attached,blocked,budget)
                    # Route every event above. Avoid another full selection when
                    # only individual jobs advanced and the same group cannot fit.
                    waiting=(self.deferred is not None and self.deferred[1]==state and
                             budget['free_mib']<self.deferred[0])
            if git(N,'rev-parse','HEAD')!=self.revision or git(N,'status','--porcelain'):
                self.status='moved'
                self.remaining=0
                return children,errors
            if waiting:
                self.status='storage'
                return children,errors
            self.deferred=None
            options=dict(revision=self.revision,apply=not reconnect,width=self.width,topics=self.topics,groups=1,workers=self.workers)
            if self.automatic:
                if self.local_ready:options['local_ready']=True
                if self.cargo_first:options['cargo_first']=True
                if self.fresh_pair and not reconnect:
                    field,review=self.fresh_pair
                    if field in eligible and review in attached and blocked.get(review)=={field:'pending'}:
                        options['warming']=field
                result=autonomous(**options,attached=attached,triage=self.triage and not reconnect,
                                  propose=self.propose and not reconnect)
                selected=result['names']
                if (result['revision']!=self.revision or attached.intersection(selected)
                        or len(progress_sources(result))!=int(bool(selected))):
                    raise Halt('unexpected automatic refill')
                if reconnect:
                    # Under pressure the selector is preview-only. Accept just
                    # the original eligible pair, rechecking competing work.
                    if (selected!=[reconnect] or result['pending_reviews']!=selected
                            or result['added'] or result.get('advisory')):
                        return children,errors
                    with snapshot(registry.db) as c:
                        if unserved_review(c,self.revision,attached)!=reconnect:return children,errors
            else:
                result=frontier(**options)
                selected=result['added']
            self.reports.append(dict(revision=self.revision,after=eligible[0] if len(eligible)==1 else eligible,
                added=result['added'],names=selected,
                cases=sum(t['cases'] for t in result['batches']),remaining=len(result['remaining']),
                capacity=result.get('capacity')))
            if any(b.get('cargo_first') for b in result['batches']):self.reports[-1]['cargo_first']=True
            for key in ('auto_width','field_workers','proposals_oversize','deferred_tools','proposal_alternate_source'):
                if result.get(key):self.reports[-1][key]=result[key]
            if not selected:
                if (result.get('capacity') or {}).get('paused'):
                    self.status='hold'
                    self.deferred=None
                    return children,errors
                if result['remaining'] or result.get('deferred_space'):
                    self.status='storage'
                    capacity=result.get('capacity') or {}
                    # A refill asks for one group. Any affordable topic can
                    # wake it, even behind a higher priority Cargo group.
                    if (self.automatic and result['remaining'] and not result.get('deferred_space')
                            and capacity.get('requested')==1 and capacity.get('admitted')==0):
                        # The actual reservation includes cold parents of
                        # already attached reviews, even after their field ran.
                        cheapest=min(checkout_mib([topic]) for topic in result['remaining'])
                        need=capacity['headroom_mib']+capacity['reserved_mib']+cheapest
                        self.deferred=(need,state)
                elif result.get('triage_deferred') or result.get('proposals_deferred'):self.status='awaiting'
                else:
                    self.status='deferred-tools' if result.get('deferred_tools') else 'covered'
                    self.remaining=0
                return children,errors
            self.remaining-=1
            self.seed(result)
            # Only the immediately preceding fresh refill can have a pending warmup.
            if (self.paired_preflight and self.automatic and self.propose and len(result['batches'])==1
                    and len(selected)==2 and selected==result['added']):
                self.fresh_pair=tuple(selected)
            if not self.remaining and self.status!='covered':self.status='limit'
            return (*children,*selected),errors
        except Exception as exc:
            self.remaining=0
            self.status='stopped'
            errors['*refill']=type(exc).__name__
            return children,errors
