"""Persist named work, select ready lanes and supervise them in the foreground.

No shell fields, imports, credentials or provider payloads are accepted as work.
An operator may select registered suites or a pinned local portfolio. A workflow
can add children from its declared actions, subject to the shared writer leases.
"""
from tree_paths import has_workspace
import json,re,time,os,subprocess as sp
from collections import Counter
from time import monotonic
from dataclasses import dataclass,asdict
from concurrent.futures import ThreadPoolExecutor,wait,FIRST_COMPLETED
from pathlib import Path
from graph import LIMIT,Fleet,Halt,encode,identity,label,I,requirements,install_dependencies
from ready import Pool
from agents import git,N
from investigate import BASE
from ledger import DB,snapshot,nodes,check_links
from rescue import promote
from workshop import exclusive
from routing import DevelopmentFeed,Routing,completion

OBSERVERS = ('sample', 'routes', 'proposals')
ADVISORY = (*OBSERVERS, 'develop')

@dataclass(frozen=True)
class Plan:
    name:str
    revision:str
    mode:str='test'
    topics:tuple=()
    linux:bool=False
    base:str=BASE
    after:tuple=()
    contract:str=''
    observation:str=''
    workers:int|None=None
    since:str|None=None
    cases:tuple=()
    source_only:bool=False

    def record(self):
        if type(self.source_only) is not bool or (self.source_only and self.mode!='develop'):
            raise ValueError('source-only requires an implementation plan')
        if not isinstance(self.cases,(list,tuple)) or (self.cases and self.mode!='develop'):
            raise ValueError('expected implementation cases')
        if self.since is not None and (self.mode!='develop' or not isinstance(self.since,str) or not re.fullmatch('[0-9a-f]{40}',self.since)):
            raise ValueError('expected an implementation comparison commit')
        if self.workers is not None and (self.mode!='test' or type(self.workers) is not int or not 1<=self.workers<=LIMIT):
            raise ValueError(f'expected 1..{LIMIT} local field workers')
        if len(label(self.name))>54:raise ValueError('name too long')
        if self.mode not in ('test','focus','acceptance','delivery','assess','host','manager',*ADVISORY):raise ValueError('unregistered work')
        if self.mode not in OBSERVERS and self.observation!='':raise ValueError('unexpected observation')
        if self.mode=='delivery':
            if self.topics or self.linux or not re.fullmatch('[0-9a-f]{64}',self.contract) or len(self.name)>47:
                raise ValueError('invalid fixed recipe')
        elif self.mode in ('host','manager'):
            if self.linux or self.topics or len(self.after)!=1 or not re.fullmatch('[0-9a-f]{64}',self.contract):
                raise ValueError('host work requires a sealed build and one parent')
        elif self.mode=='assess':
            if not self.topics or self.linux or len(self.after)!=1 or not re.fullmatch('[0-9a-f]{64}',self.contract):
                raise ValueError('assessment requires a scoped parent')
        elif self.mode=='develop':
            if not self.topics or self.linux or self.after or not re.fullmatch('[0-9a-f]{64}',self.contract):
                raise ValueError('implementation requires frozen production topics')
        elif self.mode in OBSERVERS:
            if not self.topics or self.linux or self.after or label(self.observation)==self.name or not re.fullmatch('[0-9a-f]{64}',self.contract):
                raise ValueError('invalid read-only observation')
        elif self.contract!='':raise ValueError('unexpected contract')
        if not all(re.fullmatch('[0-9a-f]{40}',s) for s in (self.base,self.revision)):raise ValueError('use full revision')
        if type(self.linux)!=bool or not isinstance(self.topics,(list,tuple)) or not all(isinstance(k,str) and re.fullmatch('[A-Z0-9-]{1,60}',k) for k in self.topics):raise ValueError('invalid field scope')
        if self.mode=='focus' and (self.linux or self.topics):raise ValueError('focus has fixed scope')
        if not isinstance(self.after,(list,tuple)) or len(self.after)>32 or any(label(n)==self.name for n in self.after):
            raise ValueError('invalid batch dependency')
        value=dict(asdict(self),topics=sorted(set(self.topics)),after=sorted(set(self.after)))
        if not self.source_only:value.pop('source_only')
        if self.workers is None:value.pop('workers')
        if self.since is None:value.pop('since')
        if self.cases:value['cases']=sorted({label(key) for key in self.cases})
        else:value.pop('cases')
        if not value['after']:value.pop('after')
        if not value['contract']:value.pop('contract')
        if not value['observation']:value.pop('observation')
        return encode(value)

def scoped(plan):
    plan.record()
    if plan.base!=BASE or (I/'current-sha').read_text().strip()!=BASE:raise Halt('baseline changed')
    if plan.mode=='delivery':
        import recipes
        recipes.resolve(plan)
    elif plan.mode=='assess':
        from field_intake import source
        source(plan,Registry())
    elif plan.mode=='host':
        from host_lane import origin
        origin(plan,Registry())
    elif plan.mode=='manager':
        from manager_lane import origin
        origin(plan,Registry())
    elif plan.mode=='sample':
        from partial_review import resolve
        resolve(plan,Registry())
    elif plan.mode=='routes':
        from catalog_routes import origin
        origin(plan,Registry())
    elif plan.mode=='develop':
        from development import resolve
        resolve(plan)
    elif plan.mode=='proposals':
        from proposals import origin
        origin(plan,Registry())
    elif plan.mode=='focus':
        import focus
        if plan.name not in focus.REGISTRY or plan.revision!=focus.REGISTRY[plan.name][1]:raise Halt('unknown pinned portfolio')
    elif plan.mode=='acceptance':
        from scenarios import subset
        if plan.linux:raise Halt('no Linux contrast recipe')
        subset(plan.topics)
    else:
        from field_suite import select
        select(plan.topics)
    if git(N,'merge-base',plan.base,plan.revision)!=plan.base or git(N,'merge-base',plan.revision,'HEAD')!=plan.revision:
        raise Halt('use a revision in the local candidate history')

class Registry:
    def __init__(self,db=DB):
        self.db=Path(db)
        self.pool=Pool(self.db,[])
        with self.pool.transaction() as c:
            c.execute("""CREATE TABLE IF NOT EXISTS flow_plan(
                name TEXT PRIMARY KEY, spec TEXT NOT NULL, stamp TEXT NOT NULL, created REAL NOT NULL)""")
            install_dependencies(c)

    def put(self,p,*,adopt=False):
        with self.pool.transaction() as c:
            return self.insert(c,p,adopt=adopt)

    def insert(self,c,p,*,adopt=False):
        """Use an existing writer transaction for all members of an admission."""
        if not c.in_transaction:raise Halt('registry requires one transaction')
        data=p.record()
        prior=c.execute("SELECT spec,stamp FROM flow_plan WHERE name=?",(p.name,)).fetchone()
        if prior:
            if tuple(prior)!=(data,identity(data)):raise Halt('name belongs to different inputs')
            self.check_edges(c,p)
            return False
        has_runs=c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone()
        if has_runs:
            old=c.execute("SELECT revision,base,state FROM flow_run WHERE name=?",(p.name,)).fetchone()
            if old and (not adopt or p.after or tuple(old)!=(p.revision,p.base,'open')):raise Halt('batch name already used')
        # Only earlier immutable declarations or existing runs qualify.
        # A dependency must attest the exact revision consumed here.
        for source in sorted(set(p.after)):
            parent=c.execute('SELECT spec,stamp FROM flow_plan WHERE name=?',(source,)).fetchone()
            if parent:
                spec=Plan(**json.loads(parent[0]))
                if spec.mode in ADVISORY:raise Halt('advisory work cannot authorize downstream work')
                if spec.name!=source or spec.record()!=parent[0] or identity(parent[0])!=parent[1]:
                    raise Halt('prerequisite definition changed')
                if spec.source_only:raise Halt('a source-only proposal cannot satisfy a prerequisite')
                rev,base=spec.revision,spec.base
            elif has_runs:
                row=c.execute('SELECT revision,base FROM flow_run WHERE name=?',(source,)).fetchone()
                if not row:raise Halt('unknown prerequisite')
                rev,base=row
            else:raise Halt('unknown prerequisite')
            if base!=p.base or (rev!=p.revision and not self.delivered(c,source,p.revision,has_runs)):
                raise Halt('prerequisite revision mismatch')
            c.execute('INSERT INTO flow_edge VALUES(?,?)',(p.name,source))
        c.execute("INSERT INTO flow_plan VALUES(?,?,?,?)",(p.name,data,identity(data),time.time()))
        return True

    @staticmethod
    def delivered(c,source,revision,has_runs):
        if not has_runs:return False
        row=c.execute("""SELECT result FROM job j JOIN flow_node n USING(id)
            WHERE n.run=? AND j.role='handoff' AND j.state='done'""",(source,)).fetchone()
        return bool(row and json.loads(row[0] or '{}').get('local')==revision)

    @staticmethod
    def check_edges(c,p):
        actual={r[0] for r in c.execute('SELECT source FROM flow_edge WHERE child=?',(p.name,))}
        if actual!=set(p.after):raise Halt('dependency list changed')

    @staticmethod
    def _dependencies(names,read):
        seen=set()
        examine=list(names)
        while examine:
            name=examine.pop()
            if name in seen:continue
            seen.add(name)
            gates=read(name)
            if not gates:continue
            # Keep every reason for waiting, but only pending parents can run.
            pending=[source for source,state in gates.items() if state=='pending']
            examine.extend(pending)
            yield name,gates,pending

    def blocked(self,only=None):
        with snapshot(self.db) as c:
            if only is None:
                return {r[0]:gates for r in c.execute('SELECT DISTINCT child FROM flow_edge ORDER BY child')
                        if (gates:=requirements(c,r[0]))}
            # Local review admission follows the same order as discovery.
            waiting={name:gates for name,gates,_ in self._dependencies(only,lambda n:requirements(c,n))}
            return dict(sorted(waiting.items()))

    def prerequisites(self,names,blocked,*,local_only=False):
        parents={p for _,_,pending in self._dependencies(names,blocked.get) for p in pending}
        if not parents:return []
        return self.pending(local_only=local_only,only=parents)

    @staticmethod
    def registered(c,name):
        """Read the sealed definition in the caller's snapshot, without creating a pool."""
        row=c.execute("SELECT spec,stamp FROM flow_plan WHERE name=?",(label(name),)).fetchone()
        if not row:raise Halt('unknown plan '+name)
        plan=Plan(**json.loads(row[0]))
        if name!=plan.name or plan.record()!=row[0] or row[1]!=identity(row[0]):raise Halt('registry changed')
        Registry.check_edges(c,plan)
        return plan

    def load(self,name):
        with snapshot(self.db) as c:
            plan=self.registered(c,name)
            if requirements(c,name):raise Halt('waiting for upstream acceptance')
        return plan

    def pending(self,*,local_only=False,only=None,source_only=False):
        with snapshot(self.db) as c:
            # Named recovery already has the transitive parent set. Restrict
            # the indexed lookup before probing any jobs or evidence gates.
            sql="SELECT p.name,p.spec FROM flow_plan p"
            where=["coalesce(json_extract(p.spec,'$.source_only'),0)=?"]
            args=[int(source_only)]
            if only is not None:
                where.append("p.name IN (SELECT value FROM json_each(?))")
                args.append(json.dumps(sorted(only)))
            if c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone():
                sql+=" LEFT JOIN flow_run f USING(name)"
                where.append("""(f.name IS NULL OR (f.state='open' AND (
                      NOT EXISTS(SELECT 1 FROM flow_node n WHERE n.run=p.name) OR
                      EXISTS(SELECT 1 FROM flow_node n JOIN job j USING(id)
                          WHERE n.run=p.name AND j.state IN ('ready','waiting','running')))))""")
            if where:sql+=" WHERE "+" AND ".join(where)
            # Name-index traversal must preserve insertion order for ties.
            rows=c.execute(sql+" ORDER BY p.created,p.rowid",args)
            return [r[0] for r in rows if (not local_only or json.loads(r[1])['mode'] in ('test','acceptance','manager'))
                    and not requirements(c,r[0])]

def declare(plan, *, prepare_master=False, coverage=None, master_check=None):
    if prepare_master and (plan.mode!='develop' or plan.source_only):
        raise Halt('master preparation requires regular development')
    scoped(plan)
    with exclusive('definition-'+plan.name):
        reg=Registry()
        if plan.mode in ('test','acceptance','assess','develop'):
            with snapshot() as c:
                known=c.execute('SELECT 1 FROM flow_plan WHERE name=?',(plan.name,)).fetchone()
            if (prepare_master and known) or (not known and has_workspace(I,plan.name)):
                raise Halt('choose a fresh batch name')
            if prepare_master:
                from development import prepare_master as check_master
                seat = check_master(plan, coverage=coverage)
                if master_check is not None:
                    master_check.update(seat)
                # Do not publish a plan if the checkout or its contract changed during the audit.
                scoped(plan)
        return reg.put(plan,adopt=plan.mode=='focus')

def replayable(p,db=DB):
    """Replay only a complete field without reinstalling its disposable dependencies."""
    if p.mode!='test':return False
    with snapshot(db) as c:
        if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone():
            return False
        rows=c.execute("""SELECT r.state,r.revision,r.base,j.role,j.state,j.result IS NOT NULL
              FROM flow_run r JOIN flow_node n ON r.name=n.run JOIN job j USING(id)
              WHERE n.run=?""",(p.name,)).fetchall()
    return (sum(r[3]=='aggregate' for r in rows)==1 and
        all(tuple(r[:3])==('open',p.revision,p.base) and r[4]=='done' and r[5] for r in rows))

def build(p,*,cache=None,paired=None):
    scoped(p)
    with exclusive('definition-'+p.name):
        observe=cache and cache.fresh(p)
        if p.mode=='manager':
            from manager_lane import Manager
            return Manager(p,Registry()).flow,None
        if p.mode in ('focus','delivery','assess','host',*ADVISORY):
            from model_session import provider
            if provider.locked():raise Halt('use hive flow live to attach model work')
            if p.mode=='host':
                from host_lane import Lane
                return Lane(p,Registry()).flow,None
            if p.mode=='sample':
                from partial_review import Sample
                return Sample(p,Registry()).flow,None
            if p.mode=='routes':
                from catalog_routes import Routes
                return Routes(p,Registry(),paired=paired).flow,None
            if p.mode=='develop':
                from development import Development
                return Development(p,Registry(),paired=paired).flow,None
            if p.mode=='proposals':
                from proposals import Proposals
                return Proposals(p,Registry(),paired=paired).flow,None
            if p.mode=='assess':
                from field_intake import Assessment,source
                from assessment_gate import prepare
                prepare(p,source(p,Registry()))
                return Assessment(p,Registry()).flow,None
            if p.mode=='delivery':
                import recipes
                pool=recipes.build(p)
                if observe:cache.register(p)
                return pool,None
            from focus import launch
            return launch(p.name),None
        if p.mode=='acceptance':
            from scenarios import Scenarios
            group=Scenarios(p.name,p.revision,topics=p.topics,linux=p.linux)
        else:
            from field_suite import Field
            replay=replayable(p)
            if replay:
                from assessment_gate import restore_field
                if not audit_proofs(p.name)['passed']:raise Halt('changed field evidence')
                restore_field(p)
            group=Field(p.name,p.revision,topics=p.topics,linux=p.linux,prepare=not replay,workers=p.workers)
            if not replay:
                # Reclaim expired leases before choosing which generated files
                # have consumers. The definition lock still protects this tree.
                states=group.pool.states()
                if {'running','blocked'}.intersection(states.values()):
                    promote(group.pool,field=group)
                if states.get('build')=='done':
                    from field_recovery import recover_bundle
                    recover_bundle(group)
            if replay and (set(group.pool.states().values())!={'done'} or not audit_proofs(p.name)['passed']):
                raise Halt('incomplete replay')
            if observe:cache.register(p)
        return group.pool,group.summary

def audit_proofs(name=None,db=DB):
    with snapshot(db) as c:
        if name:nodes(c,label(name))
        sql="SELECT j.result FROM flow_node n JOIN job j USING(id) WHERE j.result IS NOT NULL"
        entries=[json.loads(row[0]) for row in c.execute(sql+(" AND n.run=?" if name else ""), (name,) if name else ())]
    evidence=check_links(entries)
    broken={k:v for k,v in evidence.items() if v!='verified'}
    return dict(verified=len(evidence)-len(broken),invalid=broken,records=len(entries),passed=bool(evidence) and not broken)

def inspect_task(name,db=DB):
    run,sep,key=name.partition(':')
    if not key or not sep:raise Halt('use a run:task name')
    with snapshot(db) as c:
        data=nodes(c,label(run))
        item=next((n for n in data['nodes'] if n['id']==name),None)
        if not item:raise Halt('unknown task')
        import admission_log
        admission_log.attach(c,[item])
        # Event notes can include agent replies, so leave them in private storage.
        events=[dict(r) for r in c.execute('SELECT at,state,attempt FROM event WHERE id=? ORDER BY rowid',(name,))]
        return dict(run=run,base=data['base'],revision=data['revision'],item=item,events=events)

def publish_and_reschedule(publish):
    # Coalesce intervening events. The reporter should yield to the work it
    # observes, including on a large history or during a native build.
    start = monotonic()
    error = None
    try:
        publish()
    except Exception as exc:
        # A failed export still consumed the reporter's budget.
        error = type(exc).__name__
    end = monotonic()
    return end + min(10, 4 * (end - start)), error


class Station:
    def __init__(self,registry=None,loader=build,*,source_only=False):
        self.source_only=source_only
        self.registry=registry or Registry()
        self.loader=loader
        self.checks={}
        self.fleet=Fleet([])
        self.errors={}
        self.cache=None

    def prepare(self,name,*,paired=None):
        plan=self.registry.load(name)
        if plan.source_only!=self.source_only:raise Halt('use the registered development mode')
        if self.loader is build and paired is not None:
            pool,summary=build(plan,cache=self.cache,paired=paired)
        else:
            pool,summary=(build(plan,cache=self.cache) if self.cache and self.loader is build else self.loader(plan))
        if pool.db!=self.registry.db or (pool.run_id,pool.revision,pool.base)!=(plan.name,plan.revision,plan.base):
            raise Halt('handler does not match registered contract')
        return pool,summary

    def accept(self,name,prepared,*,resume=False,retry=False):
        pool,summary=prepared
        with snapshot(self.registry.db) as c:
            state=c.execute('SELECT state FROM flow_run WHERE name=?',(name,)).fetchone()[0]
            if requirements(c,name):raise Halt('upstream changed during checkout')
        if resume and state=='paused':pool.resume()
        elif state!='open':raise Halt('run is '+state)
        if retry:promote(pool,round_limit=1)
        self.fleet.attach(pool)
        self.checks[name]=summary

    def attach(self,name,*,resume=False,retry=False):
        if name not in self.checks:self.accept(name,self.prepare(name),resume=resume,retry=retry)

    def run(self,names=(),*,discover=False,retry=False,resume=False,seconds=None,publish=None,router=None,initial=None,
            paired_preflight=None):
        if seconds is not None and (not isinstance(seconds,int) or not 0<seconds<=86400):raise ValueError('invalid duration')
        requested=list(dict.fromkeys(names))
        explicit_names=frozenset(requested)
        # Only discovery and general-purpose routers inspect the entire queue.
        # The built-in route may append more requested names on every pass.
        following=isinstance(router,DevelopmentFeed)
        if self.source_only and (discover or retry or self.checks or not requested
                                 or (router is not None and not following)):
            raise Halt('source-only requires named implementation batches')
        if following and (discover or retry or resume or self.checks or self.registry.db!=router.db
                          or explicit_names!=frozenset(router.initial)):
            raise Halt('development feed requires its named foreground station')
        # Refuse a mixed selection before the first regular checkout can start
        # its audit. Per-plan checks still cover registrations added later.
        if requested and not self.source_only:
            selected=requested+list(router.follow) if following else requested
            with snapshot(self.registry.db) as c:
                if c.execute("""SELECT 1 FROM flow_plan
                        WHERE name IN (SELECT value FROM json_each(?))
                        AND json_extract(spec,'$.source_only')=1 LIMIT 1""",
                        (json.dumps(selected),)).fetchone():
                    raise Halt('source-only batches require a separate live --source-only run')
        scope=None if discover or (router is not None and not following) else requested
        if router is None and self.loader is build and not self.source_only:router=Routing()
        if not discover and not self.checks and not requested:raise Halt('no work specified')
        end=None if seconds is None else time.time()+seconds
        # Initial request order only. Never emit names, absolute times or results.
        timing={k:dict(unblocked=None,checkout=None,warmup=None) for k in requested} if paired_preflight else {}
        unseen=set(timing)
        origin=monotonic() if timing else None
        def elapsed():
            return round(monotonic()-origin,6)
        from model_session import provider
        import prepare_ahead
        local_only=self.loader is build and provider.locked()
        defer=independent=observers=paired_busy=fresh=development=None
        reservations=[]
        observer_trees=review_trees=warmup_choice=None
        if self.loader is build and not (self.source_only or local_only or discover or retry or resume or self.checks):
            if self.fleet.admission is not None and not (initial or paired_preflight):
                development=prepare_ahead.single_development(self.registry,requested)
            defer=prepare_ahead.shared_triage(initial,requested)
            independent=prepare_ahead.independent_pair(self.registry,initial,requested)
            if paired_preflight and not initial:
                hints=prepare_ahead.paired_hints(self.registry,paired_preflight,requested)
                if hints:
                    observers,fresh=hints
                    batch_index={b['field']:i for i,b in enumerate(paired_preflight['batches'],1)}
                    if not observers:
                        review_trees=dict(fresh)
                        observer_trees={row['name']:row['field'] for row in
                                        (paired_preflight['proposals'],paired_preflight['triage'])}
                if observers:
                    pending={b['assessment']:{b['field']:'pending'} for b in paired_preflight['batches']}
        # Neither checkout nor reporting occupies the dispatch loop or an agent lease.
        loading={}
        warming={}
        warmed={}
        last=view=route=cursor=None
        next_view=0
        timed_out=False
        def expired():
            return end is not None and time.time()>=end
        def stop_admission():
            nonlocal timed_out
            if expired():timed_out=True
            return timed_out
        def start(operation,*args,_timing=None,**kwargs):
            # A queued preparation may outlive its slot in the foreground.
            if expired():return
            if _timing is None:return operation(*args,**kwargs)
            _timing['started']=elapsed()
            try:
                result=operation(*args,**kwargs)
            except Exception:
                _timing['state']='failed'
                raise
            finally:
                _timing['ended']=elapsed()
            _timing['state']='deferred' if type(result) is str and result=='deferred' else 'returned'
            return result
        def submit(key,phase,operation,*args,**kwargs):
            if key in timing:
                step=dict(submitted=elapsed(),started=None,ended=None,state='not_started')
                if phase=='checkout':step['attached']=None
                timing[key][phase]=step
                kwargs['_timing']=step
            return preparation.submit(start,operation,*args,**kwargs)
        def checkout(name,*,paired=False):
            nonlocal paired_busy
            if paired:
                if loading or warming:raise Halt('both preparation threads must be available')
                paired_busy=name
                future=submit(name,'checkout',self.prepare,name,paired=preparation)
                reservations.append(name)
            else:
                future=submit(name,'checkout',self.prepare,name)
            loading[name]=future
            future.add_done_callback(lambda _:self.fleet.signal.set())
        def available(blocked):
            if self.source_only:return []
            if discover:return self.registry.pending(local_only=local_only)
            return self.registry.prerequisites(requested,blocked,local_only=local_only)
        def outstanding():
            if loading or warming or route or self.fleet.pending():return True
            # The last in-flight action may unlock a batch that the fleet
            # never attached. Only count work in this invocation's scope.
            blocked=self.registry.blocked(scope)
            unattached=set(requested).difference(self.checks,self.errors,blocked)
            return bool(unattached or available(blocked))
        def refresh(fleet):
            nonlocal last,view,next_view,route,cursor,observers,paired_busy,observer_trees,review_trees,warmup_choice
            for name,future in list(loading.items()):
                if not future.done():continue
                if expired():return
                del loading[name]
                if paired_busy==name:paired_busy=None
                explicit=name in explicit_names
                step=timing[name]['checkout'] if name in timing else None
                try:
                    self.accept(name,future.result(),resume=explicit and resume,retry=explicit and retry)
                except Exception as exc:
                    if explicit and not discover and len(requested)==1:raise
                    self.errors[name]=type(exc).__name__
                    if step and step['state']=='returned':step['state']='rejected'
                else:
                    if step:step.update(state='attached',attached=elapsed())
            if route and route.done():
                if expired():return
                try:
                    children,errors=route.result()
                    self.errors.update(errors)
                    for child in children:
                        if child not in requested:requested.append(child)
                except Exception as exc:
                    self.errors['*routing']=type(exc).__name__
                route=None
            blocked=self.registry.blocked(scope)
            for key in tuple(unseen):
                if key not in blocked:
                    timing[key]['unblocked']=elapsed()
                    unseen.remove(key)
            for key,job in list(warming.items()):
                if not job.done():continue
                if expired():return
                del warming[key]
                try:warmed[key]=job.result()
                except Exception as exc:warmed[key]={'deferred':type(exc).__name__}
            # A follow-up must never conceal a failed initial checkout. Once
            # preflight attaches, the initial jobs can still be in flight.
            if router and not route and (not following or explicit_names.issubset(self.checks)):
                stamp=router.stamp(self.registry,requested,blocked)
                if stamp is not None and stamp!=cursor:
                    if stop_admission():return
                    cursor=stamp
                    route=decisions.submit(start,router.run,self.registry,tuple(requested),blocked,
                                           discover=discover,local_only=local_only)
                    route.add_done_callback(lambda _:fleet.signal.set())
            other=available(blocked)
            # A ready assessment, added prerequisite, refill or failure cancels
            # any outstanding preference. Never preempt a checkout in progress.
            if observers and (self.errors or len(requested)!=len(explicit_names) or set(other)-explicit_names
                              or any(blocked.get(k)!=v for k,v in pending.items())):
                observers=None
            candidates=(*[k for k in requested if k not in blocked],*other)
            held=None
            for name in candidates:
                if name in self.checks or name in self.errors or name in loading or name in warming:continue
                if paired_busy or len(loading)+len(warming)>=2:break
                if stop_admission():return
                if (name==development and requested==[name] and not other and
                        not (loading or warming or self.checks or self.errors)):
                    checkout(name,paired=True)
                    break
                if observers and name in observers:
                    # Wait for the other field without occupying the idle thread.
                    if loading or warming:break
                    current=prepare_ahead.paired_preflight(self.registry,paired_preflight,requested,
                                                           attached=self.checks)
                    if stop_admission():return
                    if current==observers:
                        checkout(name,paired=True)
                        break
                    observers=None
                # All four checkouts need the same source lock. Leave only the
                # new triage unsubmitted until the paired warmup gets one turn.
                if name==defer and len(requested)==len(explicit_names) and not self.errors:
                    held=name
                    continue
                checkout(name)
            # Runnable checkouts always go first. Once both fields have attached,
            # the sole observer can overlap one warmup on the other checkout.
            overlap=None
            if independent and not self.errors and len(requested)==len(explicit_names):
                observer,fields,pair=independent
                if loading.keys()=={observer} and self.checks.keys()==fields and pair[0] not in warmed:
                    overlap=pair
            # Below the double-reservation threshold both observers prepare
            # normally. Try the first free thread once, only on a different tree.
            busy_source=review=None
            if ((observer_trees or review_trees) and len(loading)==1 and not warming and not self.errors and
                    len(requested)==len(explicit_names) and not (set(other)-explicit_names)):
                busy,=loading
                if (observer_trees and
                        (self.checks.keys()|loading.keys())==(observer_trees.keys()|set(observer_trees.values()))):
                    busy_source=observer_trees.get(busy)
                    observer_trees=None
                # A review may already have started before both observers attach.
                # Only its pending sibling can now warm on the other tree.
                elif (review_trees and busy in review_trees and not warmed and
                      self.checks.keys()==explicit_names-review_trees.keys()):
                    review,=(pair for pair in fresh if pair[0]!=busy)
                    review_trees=None
            if (self.loader is build and not self.source_only and not local_only and not warming and
                    (not loading or overlap or busy_source or review)):
                comparison={} if fresh else None
                ahead=prepare_ahead.select(self.registry,requested,self.checks,blocked,
                           set(warmed)|set(loading)|set(self.errors)|set(self.checks),discover=discover,
                           fresh=fresh if not self.errors and len(requested)==len(explicit_names) else None,
                           comparison=comparison)
                if overlap:ahead=[pair for pair in ahead if pair==overlap]
                # Never advance the runner-up just because its tree is free.
                if (busy_source or review) and (
                        (busy_source and (not comparison or ahead[0][1]==busy_source)) or
                        (review and ahead!=[review]) or
                        prepare_ahead.paired_hints(self.registry,paired_preflight,requested,
                                                   attached=self.checks)!=(None,fresh) or loading[busy].done()):
                    ahead=[]
                if held and not ahead:
                    if stop_admission():return
                    checkout(held)
                for key,parent in ahead[:1]:
                    if stop_admission():return
                    job=submit(key,'warmup',prepare_ahead.prepare,self.registry,key,parent)
                    warming[key]=job
                    if comparison:
                        choices=[dict(batch=batch_index[k],**row) for k,row in comparison.items()]
                        warmup_choice=dict(candidates=choices,submitted=batch_index[parent],
                                           reordered=batch_index[parent]!=choices[0]['batch'])
                    job.add_done_callback(lambda _:fleet.signal.set())
            if view and view.done():
                next_view,error=view.result()
                if error:self.errors['*view']=error
                else:self.errors.pop('*view',None)
                view=None
            if publish and not view and monotonic()>=next_view:
                with snapshot(self.registry.db) as c:
                    stamp=(c.execute('SELECT max(rowid) FROM event').fetchone()[0],tuple(sorted(self.checks)))
                if stamp!=last:
                    view=reporting.submit(publish_and_reschedule,publish)
                    last=stamp
        with ThreadPoolExecutor(max_workers=2) as preparation, ThreadPoolExecutor(max_workers=1) as reporting, ThreadPoolExecutor(max_workers=1) as decisions:
            while True:
                result=self.fleet.run(until=end,refresh=refresh,interval=.55)
                if expired():
                    timed_out=timed_out or outstanding()
                    for job in warming.values():job.cancel()
                    if route:route.cancel()
                    for f in loading.values():f.cancel()
                    break
                # An empty fleet just refreshed the queue. While the first
                # checkout is pending, wait for it before scanning again.
                if self.checks or not loading or scope is None:
                    before=set(self.checks)
                    refresh(self.fleet)
                    if expired() or before!=set(self.checks):continue
                if loading or warming or route:
                    wait((*loading.values(),*warming.values(),*([route] if route else [])),timeout=.4,return_when=FIRST_COMPLETED)
                    continue
                reopened=False
                for p in self.fleet._snapshot():
                    if 'blocked' not in result[p.run_id].values():continue
                    with snapshot(p.db) as c:
                        if p._run(c)['state']!='open':continue
                    if stop_admission():break
                    if promote(p,round_limit=1):reopened=True
                if reopened:continue
                # A named successor can become ready while the last pool is
                # being promoted. Observe just this finite feed before exit.
                if following and set(router.follow).difference(requested) and not expired():
                    refresh(self.fleet)
                    if route or loading or warming:continue
                break
        if publish:
            try:
                publish()
                self.errors.pop('*view',None)
            except (OSError,ValueError,sp.SubprocessError) as exc:self.errors['*view']=type(exc).__name__
        output={}
        ok=True
        for name,states in result.items():
            item={'counts':dict(Counter(states.values()))}
            with snapshot(self.registry.db) as c:
                status=nodes(c,name)
            item['stage']=status['stage']
            if self.checks[name] and status['stage'] in ('done','failed','incomplete'):
                item['summary']=self.checks[name]()
                ok=ok and bool(item['summary']['passed'])
            ok=ok and status['stage']=='done' and bool(states)
            output[name]=item
        barriers={n:reasons for n,reasons in self.registry.blocked(scope).items() if discover or n in requested}
        # A requested follow-up is part of completion even if it was never
        # admitted. Do not add it to checkout scope before the router approves.
        required=set(requested).union(router.follow) if following else requested
        if any(n not in output for n in required):ok=False
        return dict(finished=bool(ok and not self.errors and not barriers and not timed_out),
                    **completion(output,self.errors,barriers,required,timed_out),
                    batches=output,errors=self.errors,waiting=barriers,timed_out=timed_out,prepared=warmed,
                    **(dict(paired_reservations=reservations,warmup_choice=warmup_choice,
                            paired_timing=list(timing.values())) if paired_preflight else {}))
