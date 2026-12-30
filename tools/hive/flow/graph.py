"""Durable, revision-scoped execution over the same SQLite writer and worker leases as ready.py.
Only local, versioned handlers can create specs. No program or path from a model is executed.
"""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor, wait, FIRST_COMPLETED
from dataclasses import asdict, dataclass, field
from graphlib import TopologicalSorter
import hashlib
import json
import re
import time
import threading
from typing import Callable

from source_map import I
from ready import Job, Pool, ProviderPaused
import admission_log
from model_session import usage_scope
from capacity import (LIMIT, TTL, WINDOW, model_allowance, current as admission_limit,
                      model_limit, remote_limit, install_votes)

OFFER_TTL = 1.6
OVERSIZE_FAILURE = {"type":"RuntimeError","reason":"OversizeResponse"}


class Halt(ValueError):
    """A decision or invalid contract cannot be repaired by retrying the same request."""


@dataclass(frozen=True)
class Spec:
    name: str
    role: str
    params: dict = field(default_factory=dict)
    after: tuple[str, ...] = ()
    risk: int = 1
    attempts: int = 2
    timeout: float | None = None


@dataclass(frozen=True)
class Action:
    work: Callable
    remote: bool = False
    resources: Callable = lambda spec: ()
    children: tuple[str, ...] = ()
    version: str = "1"
    timeout: float | None = None

    def limit(self, spec):
        maximum = self.timeout if self.timeout is not None else (1800 if self.remote else 3600)
        if spec.timeout is None:
            return maximum
        if type(spec.timeout) not in (int, float) or not 0 < spec.timeout <= maximum:
            raise ValueError("task timeout must fit within its action deadline")
        return spec.timeout


@dataclass(frozen=True)
class Result:
    data: dict
    children: list[Spec] = field(default_factory=list)


@dataclass(frozen=True)
class Context:
    name: str
    spec: Spec
    revision: str
    base: str
    attempt: int
    token: str
    inputs: dict
    parent: dict | None
    alive: Callable
    oversize_retry: bool = False


def encode(obj):
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)


def identity(obj):
    return hashlib.sha256(encode(obj).encode()).hexdigest()


def label(key):
    if not isinstance(key, str) or not re.fullmatch(r"[a-z0-9][a-z0-9_.-]{0,79}", key):
        raise ValueError("invalid name")
    return key

def install_dependencies(c):
    c.execute("""CREATE TABLE IF NOT EXISTS flow_edge(
        child TEXT NOT NULL, source TEXT NOT NULL, PRIMARY KEY(child,source))""")

def requirements(c,run):
    """A complete queue may still contain failed, skipped or disputed evidence."""
    sources=[r[0] for r in c.execute('SELECT source FROM flow_edge WHERE child=? ORDER BY source',(run,))]
    if not sources:return {}
    if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone():
        return dict.fromkeys(sources,'pending')
    wait={}
    for source in sources:
        row=c.execute("SELECT state FROM flow_run WHERE name=?",(source,)).fetchone()
        if not row or row[0]!='open':
            wait[source]=row[0] if row else 'pending'
            continue
        states={r[0] for r in c.execute("SELECT DISTINCT j.state FROM flow_node n JOIN job j USING(id) WHERE n.run=?",(source,))}
        if states!={'done'}:
            wait[source]='blocked' if 'blocked' in states else 'pending'
            continue
        for role,result in c.execute("""SELECT j.role,j.result FROM flow_node n JOIN job j USING(id)
                WHERE n.run=? AND j.role IN ('aggregate','audit-part','handoff')""",(source,)):
            payload=json.loads(result or '{}')
            if role=='aggregate' and (payload.get('failed') or payload.get('skipped')):
                from rechecks import replacement
                if not replacement(c,source,payload):
                    wait[source]='incomplete'
            if role=='audit-part' and payload.get('verdict')!='pass':
                wait[source]='review'
            if role=='handoff' and not payload.get('local'):
                wait[source]='unpublished'
    return wait


def topo(edges):
    for key, deps in edges.items():
        if not set(deps) <= edges.keys():
            raise ValueError(f"missing dependency for {key}")
    return tuple(TopologicalSorter(edges).static_order())


def unlock_count(c,run):
    # Count only real waiting consumers that can proceed on this batch alone.
    return sum(1 for child, in c.execute('''SELECT e.child FROM flow_edge e
        LEFT JOIN flow_run r ON r.name=e.child
        WHERE e.source=? AND (r.name IS NULL OR r.state='open') AND
        NOT EXISTS(SELECT 1 FROM flow_node n WHERE n.run=e.child)''',(run,))
        if requirements(c,child)=={run:'pending'})

def rank(rows, edges, order, now, releases=0):
    # Propagate urgency upstream. Use sets so a diamond unlock is counted once.
    scores, reach, length = {}, {}, {}
    for key in order:
        scores[key] = rows[key]["risk"]
        length[key] = 0
        reach[key] = set()
    for key in reversed(order):
        if rows[key]["state"] not in ("waiting","ready"):
            continue
        for dep in edges[key]:
            scores[dep] = max(scores[dep], scores[key])
            length[dep] = max(length[dep], length[key]+1)
            reach[dep].add(key)
            reach[dep].update(reach[key])
    def priority(key):
        age = max(0, int((now-rows[key]["created"])/180))
        role=rows[key].get("role")
        # An actual fan-in closes a live set of results and exposes failures.
        # Assign a bounded advantage only when all of its inputs really arrived.
        # An empty summary, or one still waiting, cannot claim this advantage.
        closing=(role=="aggregate" and bool(edges[key]) and rows[key]["state"]=="ready"
                 and all(rows[dep]["state"]=="done" for dep in edges[key]))
        if (role in ("aggregate","handoff") and releases) or closing:
            bonus=2 if closing else 0
            return (-(max(5,scores[key])+age+bonus),-len(reach[key])-releases,-length[key]-1,rows[key]["ordinal"])
        return (-(scores[key]+age), -len(reach[key]), -length[key], rows[key]["ordinal"])
    return priority


_DEFAULT_PARALLEL = object()


class Flow(Pool):
    """Names and dependencies are scoped to siblings. A split is a join barrier for its consumers."""
    def __init__(self, db, run, revision, base, actions, *, lease=120, max_nodes=700,
                 max_depth=4, parallel=_DEFAULT_PARALLEL, window=WINDOW):
        # Only default, entirely model-backed queues can borrow extra capacity.
        # Keep explicit per-run limits, local suites and stored manifests intact.
        self.elastic = parallel is _DEFAULT_PARALLEL and all(a.remote for a in actions.values())
        if parallel is _DEFAULT_PARALLEL:
            parallel = LIMIT
        if not (1<=parallel<=LIMIT and 1<=max_nodes<=10000 and 0<=max_depth<=12):
            raise ValueError("unsafe limits")
        if not all(re.fullmatch("[0-9a-f]{40}",v) for v in (revision,base)):
            raise ValueError("expected full commit ids")
        self.run_id=label(run)
        self.prefix=run+":"
        self.revision, self.base=revision, base
        self.actions=dict(actions)
        if any(a.timeout is not None and (type(a.timeout) not in (int,float) or not 0<a.timeout<=86400)
               for a in self.actions.values()):
            raise ValueError("invalid runtime limit")
        self.parallel, self.max_nodes, self.max_depth=parallel, max_nodes, max_depth
        self.window=window
        self.cooldown=0
        self.wake=threading.Event()
        super().__init__(db,[],lease)
        manifest = identity([revision,base,max_nodes,max_depth,parallel,
                             {k:[a.remote,a.children,a.version]+([] if a.timeout is None else [a.timeout])
                              for k,a in actions.items()}])
        fixed_manifest = manifest
        if self.elastic:
            manifest = identity([fixed_manifest, 'elastic-model-v1'])
        with self.transaction() as c:
            install_dependencies(c)
            c.execute("""CREATE TABLE IF NOT EXISTS flow_run
             (name TEXT PRIMARY KEY, revision TEXT, base TEXT, manifest TEXT, state TEXT, created REAL)""")
            c.execute("""CREATE TABLE IF NOT EXISTS flow_node
             (id TEXT PRIMARY KEY, run TEXT, parent TEXT, definition TEXT,
              resources TEXT, created REAL, due REAL DEFAULT 0, risk INTEGER)""")
            c.execute("CREATE INDEX IF NOT EXISTS by_run ON flow_node(run,parent)")
            c.execute("CREATE INDEX IF NOT EXISTS event_id ON event(id)")
            c.execute("CREATE INDEX IF NOT EXISTS job_state ON job(state,until_time)")
            c.execute("CREATE TABLE IF NOT EXISTS flow_deadline(token TEXT PRIMARY KEY, id TEXT UNIQUE, deadline REAL)")
            c.execute("""CREATE TABLE IF NOT EXISTS flow_offer(
                         id TEXT PRIMARY KEY, priority TEXT, remote INTEGER, expires REAL)""")
            install_votes(c)
            c.execute("""CREATE TABLE IF NOT EXISTS flow_model_demand(
                         owner TEXT PRIMARY KEY, id TEXT NOT NULL, expires REAL NOT NULL)""")
            c.execute("""CREATE TRIGGER IF NOT EXISTS release_model_demand AFTER DELETE ON flow_capacity
                         BEGIN DELETE FROM flow_model_demand WHERE owner=OLD.owner; END""")
            c.execute("""CREATE TABLE IF NOT EXISTS flow_lease_kind(
                         event_row INTEGER, at REAL, remote INTEGER NOT NULL CHECK(remote IN (0,1)),
                         PRIMARY KEY(event_row,at)) WITHOUT ROWID""")
            c.execute("""CREATE TABLE IF NOT EXISTS flow_probe(
                         id TEXT PRIMARY KEY, window TEXT, epoch INTEGER, UNIQUE(window,epoch))""")
            c.execute("""CREATE TRIGGER IF NOT EXISTS release_probe AFTER UPDATE OF state ON job
                       WHEN OLD.state='running' AND NEW.state<>'running'
                       BEGIN DELETE FROM flow_probe WHERE id=OLD.id; END""")
            c.execute("""CREATE TRIGGER IF NOT EXISTS free_flow_deadline AFTER UPDATE OF state ON job
                       WHEN OLD.state='running' AND NEW.state<>'running'
                       BEGIN DELETE FROM flow_deadline WHERE token=OLD.token; END""")
            c.execute("INSERT OR IGNORE INTO flow_run VALUES(?,?,?,?,?,?)",
                      (run,revision,base,manifest,'open',time.time()))
            prior = self._run(c)["manifest"]
            if prior == fixed_manifest:
                # Existing queues and explicit limits never acquire a new budget on resume.
                self.elastic = False
            elif prior != manifest:
                raise ValueError("revision, baseline, budget or handler version changed; use a new run")

    def _run(self,c):
        return c.execute("SELECT * FROM flow_run WHERE name=?",(self.run_id,)).fetchone()

    def _transition(self,source,target):
        with self.transaction() as c:
            if self._run(c)['state'] not in source:
                raise ValueError("invalid transition")
            c.execute("UPDATE flow_run SET state=? WHERE name=?",(target,self.run_id))
            if target=='stale':
                # Hold active leases until the worker returns or expires.
                self._retire(c)
        self.wake.set()

    def _retire(self,c):
        for row in c.execute("""SELECT j.id,j.attempt FROM job j JOIN flow_node n ON j.id=n.id
                     WHERE n.run=? AND j.state IN ('ready','waiting')""",(self.run_id,)).fetchall():
            c.execute("UPDATE job SET state='stale' WHERE id=?",(row['id'],))
            self.mark(c,row['id'],row['attempt'],'stale','revision superseded')

    def pause(self):
        self._transition(('open',),'paused')

    def resume(self):
        self._transition(('paused',),'open')

    def supersede(self):
        self._transition(('paused','open'),'stale')

    def _graph(self,c):
        rows={r['id']:dict(r) for r in c.execute("""
            SELECT n.id,n.parent,n.definition,n.resources,n.created,n.risk,n.due,
              n.rowid AS ordinal,j.state,j.attempt,j.role,j.result,b.attempts AS budget
            FROM flow_node n JOIN job j ON n.id=j.id JOIN budget b ON j.id=b.id
            WHERE n.run=? ORDER BY n.rowid""",(self.run_id,))}
        edges={}
        for key,r in rows.items():
            r["spec"]=Spec(**json.loads(r["definition"]))
            prefix=(r['parent']+'/' if r['parent'] else self.prefix)
            edges[key]=[prefix+dep for dep in r["spec"].after]
            if r['parent']:
                edges[r["parent"]].append(key)
        return rows,edges,topo(edges)

    def _insert(self,c,specs,parent=None):
        if parent and len(specs)>25:
            raise ValueError("fanout limit")
        if len({s.name for s in specs})!=len(specs):
            raise ValueError("duplicate siblings")
        for spec in specs:
            label(spec.name)
            key=(parent+'/' if parent else self.prefix)+spec.name
            if (key.count('/')>self.max_depth or spec.role not in self.actions or
                type(spec.attempts)!=int or not 1<=spec.attempts<=4 or
                type(spec.risk)!=int or not 0<=spec.risk<=5 or not isinstance(spec.params,dict) or
                not isinstance(spec.after,(list,tuple)) or len(set(spec.after))!=len(spec.after)):
                raise ValueError("invalid task, depth, role or budget")
            for name in spec.after:
                label(name)
            self.actions[spec.role].limit(spec)
            body=asdict(spec)
            # Keep existing definitions and their immutable fingerprints readable.
            if spec.timeout is None:body.pop('timeout')
            raw=encode(body)
            if len(raw.encode())>24000:
                raise ValueError("task payload exceeds limit")
            resources=tuple(sorted(self.actions[spec.role].resources(spec)))
            if len(set(resources))!=len(resources) or not all(isinstance(x,str) and x and len(x)<350 for x in resources):
                raise ValueError("invalid resource")
            fingerprint=identity([self.base,self.revision,body,resources])
            found=c.execute("SELECT spec FROM job WHERE id=?",(key,)).fetchone()
            if found:
                if found['spec']!=fingerprint:
                    raise ValueError("task changed; supersede the run")
                continue
            c.execute("INSERT INTO job VALUES(?,?,?,'ready',0,NULL,NULL,NULL,?)",
                      (key,spec.role,fingerprint,5-spec.risk))
            c.execute("INSERT INTO budget VALUES(?,?)",(key,spec.attempts))
            c.execute("INSERT INTO flow_node VALUES(?,?,?,?,?,?,0,?)",
                      (key,self.run_id,parent,raw,encode(resources),time.time(),spec.risk))
            self.mark(c,key,0,'ready',spec.role)
        if c.execute("SELECT count(*) FROM flow_node WHERE run=?",(self.run_id,)).fetchone()[0]>self.max_nodes:
            raise ValueError("node budget exhausted")
        self._graph(c)

    def add(self,specs):
        with self.transaction() as c:
            if self._run(c)['state']=='stale':
                raise ValueError("stale run")
            self._insert(c,list(specs))
        self.wake.set()

    def _advance(self,c,rows,edges,order):
        for key in order:
            row=rows[key]
            if row["state"] not in ("ready","waiting"):
                continue
            failed=[k for k in edges[key] if rows[k]["state"] in ("blocked","stale")]
            if failed:
                row['state']='blocked'
                note=encode({"reason":"blocked prerequisite","after":failed})
            elif row['state']=='waiting' and all(rows[k]['state']=='done' for k in edges[key]):
                row['state']='done'
                note='all children finished'
            else:
                continue
            c.execute("UPDATE job SET state=? WHERE id=?",(row['state'],key))
            self.mark(c,key,row['attempt'],row['state'],note)

    def states(self):
        with self.transaction() as c:
            return {r[0][len(self.prefix):]:r[1] for r in c.execute(
                "SELECT job.id,state FROM job JOIN flow_node USING(id) WHERE run=?",(self.run_id,))}

    def renew(self,token):
        with self.transaction() as c:
            now=time.time()
            return c.execute("""UPDATE job SET until_time=min(?,COALESCE(
                       (SELECT deadline FROM flow_deadline WHERE token=?),?))
                       WHERE token=? AND state='running' AND until_time>?""",
                       (now+self.lease,token,now+self.lease,token,now)).rowcount==1

    def expire(self,c,now):
        super().expire(c,now)
        for row in c.execute("""SELECT j.id,j.attempt FROM job j JOIN flow_node n ON j.id=n.id
                 JOIN flow_run r ON n.run=r.name
                 WHERE r.state='stale' AND j.state IN ('ready','waiting')""").fetchall():
            c.execute("UPDATE job SET state='stale' WHERE id=?",(row[0],))
            self.mark(c,row[0],row[1],'stale','revision superseded')

    def claim(self):
        batch=self.claim_many(1)
        return batch[0] if batch else None

    def claim_many(self,amount):
        return [task for _,task in claim_group([self],amount)]

    def _bind(self,c,key,rows,edges,*,until=None,allowance=LIMIT):
        row=rows[key]
        handle=self.actions[row['role']]
        def details(k):
            item=rows[k]
            return json.loads(item['result']) if item['result'] else {}
        inputs={rows[k]['spec'].name:details(k) for k in edges[key]}
        parent=details(row['parent']) if row['parent'] else None
        # Expose only this fixed classification, never the previous worker's text.
        oversize=(row['role']=='develop' and row['attempt']>0 and
                  details(key)==OVERSIZE_FAILURE)
        def invoke(attempt):
            ctx=Context(key[len(self.prefix):],row['spec'],self.revision,self.base,attempt,
                        token,inputs,parent,lambda:self.current(key,token),oversize_retry=oversize)
            try:
                if not ctx.alive():
                    raise Halt("stale lease")
                # An already reserved slot may still wait for the executor
                # or the queue writer. Do not charge an unstarted attempt.
                if until is not None and time.time()>=until:
                    return {"unstarted":True}
                def validate():
                    if not ctx.alive():
                        raise Halt("stale lease")
                with model_allowance(allowance, validate), usage_scope(identity([self.revision,self.run_id])):
                    value=handle.work(ctx)
                if not isinstance(value,Result) or not isinstance(value.data,dict):
                    raise Halt("invalid result")
                if len(encode(value.data).encode())>48000:
                    raise Halt("return an artifact reference")
                return asdict(value)
            except Halt as exc:
                return {"stop":str(exc)[:200]}
            except ProviderPaused:
                raise
            except Exception as exc:
                # Persist error type only. Broker stderr and file contents are private.
                raise RuntimeError(type(exc).__name__) from None
        job=Job(key,row['role'],invoke,writes=tuple(json.loads(row['resources'])),attempts=row['budget'],
                remote=handle.remote)
        now=time.time()
        if until is not None and now>=until:return None
        claim=self.reserve(c,job,row['attempt'],now)
        token=claim[-1]
        # Individual processes also have their own kill timeout. This is a
        # second fence against hung workers continuing to renew forever.
        end=now+handle.limit(row['spec'])
        c.execute("INSERT INTO flow_deadline VALUES(?,?,?)",(token,key,end))
        # reserve just appended this event. A deferred claim can reuse the same
        # attempt number. Keep its actual registration before release_remote runs.
        c.execute("""INSERT INTO flow_lease_kind(event_row,at,remote)
                     SELECT e.rowid,e.at,r.id IS NOT NULL FROM event e LEFT JOIN flow_remote r USING(id)
                     WHERE e.id=? AND e.attempt=? AND e.state='running' ORDER BY e.rowid DESC LIMIT 1""",
                  (key,claim[1]))
        c.execute("UPDATE job SET until_time=min(until_time,?) WHERE id=?",(end,key))
        return claim

    def current(self,key,token):
        with self.transaction() as c:
            return self._run(c)['state']!='stale' and c.execute(
                "SELECT 1 FROM job WHERE id=? AND token=? AND state='running' AND until_time>?",
                (key,token,time.time())).fetchone() is not None

    def defer(self,claim,reason):
        if not reason.shared:
            self.cooldown=max(self.cooldown,reason.until)
        return self._return_claim(claim,reason)

    def _return_claim(self,claim,reason):
        ok=super().defer(claim,reason)
        with self.transaction() as c:
            if self._run(c)['state']=='stale':
                self._retire(c)
        self.wake.set()
        return ok

    def finish(self,claim,value,ok=True):
        job,n,token=claim
        key=job.key
        if ok and value=={"unstarted":True}:
            return self._return_claim(claim,'admission deadline')
        if isinstance(value,Result):
            value=asdict(value)
        with self.transaction() as c:
            if not c.execute("SELECT 1 FROM job WHERE id=? AND token=? AND state='running' AND until_time>?",
                             (key,token,time.time())).fetchone():
                return False
            status=self._run(c)['state']
            c.execute("SAVEPOINT completion")
            if status=='stale':
                state,data='stale',{}
            elif not ok:
                state,data=('ready' if n<job.attempts else 'blocked'),value
                c.execute("UPDATE flow_node SET due=? WHERE id=?",(time.time()+min(30,2**(n-1)),key))
            elif "stop" in value:
                state,data='blocked',value
            else:
                state,data='done',value['data']
                if value['children']:
                    c.execute("SAVEPOINT split")
                    try:
                        children=[Spec(**s) for s in value['children']]
                        if any(s.role not in self.actions[job.role].children for s in children):
                            raise ValueError("child role not permitted")
                        self._insert(c,children,key)
                        state='waiting'
                    except (ValueError,TypeError,KeyError) as e:
                        c.execute("ROLLBACK TO split")
                        state,data='blocked',{'stop':'invalid split','reason':str(e)[:150]}
                    c.execute("RELEASE split")
            raw=encode(data)
            changed=c.execute("""UPDATE job SET state=?,token=NULL,until_time=NULL,result=?
                      WHERE id=? AND token=? AND state='running' AND until_time>?""",
                      (state,raw,key,token,time.time()))
            if changed.rowcount!=1:
                c.execute("ROLLBACK TO completion")
                c.execute("RELEASE completion")
                return False
            c.execute("RELEASE completion")
            c.execute("DELETE FROM writer WHERE id=?",(key,))
            self.mark(c,key,n,state,raw[:350])
            if state=='blocked':
                # Persist downstream barriers even if the station goes away
                # after the independent review stops the candidate.
                self._advance(c,*self._graph(c))
        self.wake.set()
        return state!='stale'

    def run(self,*,stay=False,until=None):
        return Fleet([self]).run(stay=stay,until=until)[self.run_id]


def progress_head(ready,rows,edges,now,releases):
    """Give one stalled local prerequisite a turn, only with a live consumer."""
    if not releases or any(r['state'] in ('running','blocked') for r in rows.values()):return None
    direct={dep for key,deps in edges.items() if rows[key]['role']=='aggregate'
            and rows[key]['state']=='ready' for dep in deps}
    if not direct:return None
    # A failed observation cannot release an assessment just by draining siblings.
    candidates=set(direct)
    for k in direct:
        if rows[k]['role']!='measure':continue
        if rows[k]['state'] not in ('done','waiting'):
            candidates.update(dep for dep in edges.get(k,()) if rows[dep]['role']=='bundle')
            continue
        data=json.loads(rows[k].get('result') or '{}')
        if data.get('verdict')=='passed' and not data.get('skips'):continue
        linux=[a for a in edges[k] if rows[a].get('parent')==k and rows[a]['role']=='linux']
        if data.get('verdict')!='skipped' or len(linux)!=1:return None
        child=rows[linux[0]]
        if child['state']=='ready':candidates.add(linux[0])
        else:
            result=json.loads(child.get('result') or '{}')
            if (child['state']!='done' or result.get('case')!=data.get('case')
                or result.get('verdict')!='passed' or result.get('skips')):return None
    # A real fan-in with a waiting consumer has already earned its rank.
    # It can run immediately, without another 30 s behind long model calls.
    closing=[(pr,k) for pr,k,remote in ready if not remote and rows[k]['role']=='aggregate'
             and edges.get(k) and all(rows[dep]['state']=='done' for dep in edges[k])]
    if closing:
        pr,k=min(closing)
        return k,pr
    eligible=[(pr,k) for pr,k,remote in ready if not remote and k in candidates
              and rows[k]['role'] in ('bundle','measure','linux') and now-rows[k]['created']>=30]
    if not eligible:return None
    pr,k=min(eligible)
    age=max(0,int((now-rows[k]['created'])/180))
    return k,(min(pr[0],-5-age),pr[1]-releases,pr[2]-1,pr[3])

def _runnable(c, pools, windows, now, busy, observations):
    """Share a single eligibility snapshot between sizing and dispatch."""
    for p in pools:
        c.execute('DELETE FROM flow_offer WHERE id IN (SELECT id FROM flow_node WHERE run=?)',(p.run_id,))
        if p._run(c)['state']!='open' or requirements(c,p.run_id):
            continue
        rows,edges,order=p._graph(c)
        p._advance(c,rows,edges,order)
        running=sum(r['state']=='running' for r in rows.values())
        full=not p.elastic and running>=p.parallel
        window=windows[id(p.window)]
        ready=[]
        for key,row in rows.items():
            if row['state']!='ready':continue
            if row['due']>now:reason='cooldown'
            elif not all(rows[n]['state']=='done' for n in edges[key]):reason='dependency'
            elif full:reason='width'
            else:
                remote=p.actions[row['role']].remote
                if remote and now<window['until']:reason=admission_log.provider_gate(window)
                elif remote and now<p.cooldown:reason='cooldown'
                else:
                    resources=json.loads(row['resources'])
                    if busy.isdisjoint(resources):
                        ready.append((key,resources,remote))
                        continue
                    reason='writer'
            observations[key]=(None,row['attempt']+1,reason)
        if ready:
            yield p,rows,edges,order,running,ready


def _peer_waiting(c, owner, busy, now):
    """Check a peer's short-lived demand even if there was no slot to offer."""
    # A peer may have exited, paused its run or had its work claimed since
    # publishing. Its last poll attests the handler, cooldown and dependencies.
    for run, resources in c.execute("""
            SELECT n.run,n.resources FROM flow_model_demand d
            JOIN flow_capacity v USING(owner) JOIN job j USING(id)
            JOIN flow_node n USING(id) JOIN flow_run r ON r.name=n.run
            WHERE d.owner<>? AND d.expires>? AND d.expires<=? AND v.expires>? AND v.expires<=?
              AND r.state='open' AND j.state='ready' AND n.due<=?""",
            (owner, now, now + OFFER_TTL, now, now + TTL, now)):
        if busy.isdisjoint(json.loads(resources)) and not requirements(c, run):
            return True
    return False


def claim_group(pools,amount,*,until=None,admission=None):
    """One snapshot for all projects, then reserve disjoint workers in urgency order."""
    if not pools or (amount<=0 and admission is None):return []
    if any(p.db!=pools[0].db for p in pools) or len({p.run_id for p in pools})!=len(pools):
        raise ValueError('fleet members must use a shared queue and unique run names')
    if admission is not None:
        admission.poll()
        if amount<=0 and not admission.pending:return []
    windows={}
    for p in pools:
        if id(p.window) not in windows:windows[id(p.window)]=p.window.status()
    with pools[0].transaction() as c:
        now=time.time()
        # Both provider status and BEGIN IMMEDIATE can block.
        if until is not None and now>=until:return []
        pools[0].expire(c,now)
        active=c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0]
        remote_active=c.execute("SELECT count(*) FROM flow_remote").fetchone()[0]
        batches=[]
        observations={}
        busy=set()
        if amount>0:
            c.execute('DELETE FROM flow_offer WHERE expires<=?',(now,))
            busy={r[0] for r in c.execute("SELECT resource FROM writer")}
            batches=list(_runnable(c,pools,windows,now,busy,observations))
        expires=now+OFFER_TTL if until is None else min(now+OFFER_TTL,until)
        if admission is None:
            # A fixed foreground may not refill a shared queue above a live lower target.
            limit=min(LIMIT,admission_limit(c,now))
        else:
            waiting=any(p.elastic for p,*_ in batches)
            if amount>0 and not waiting and admission.pending:
                waiting=_peer_waiting(c,admission.owner,busy,now)
            limit=admission.decide(c,now,active,remote_active,windows.values(),waiting)

        def publish(selected):
            # Offers reserve priority, not leases. Count only successful local
            # bindings when deciding whether the shared budget actually filled.
            taken={task[0].key for _,task in selected}
            if amount>0:
                for p,rows,_,_,_,ready in batches:
                    for k,resources,remote in ready:
                        if k in taken:reason='claimed'
                        elif k in observations:continue
                        elif active+len(selected)>=limit:reason='capacity'
                        elif len(selected)>=amount:reason='width'
                        elif room<=0:reason='priority'
                        else:continue  # e.g. deadline while binding
                        observations[k]=(None,rows[k]['attempt']+1,reason)
                admission_log.record(c,now,observations,admission,active+len(selected),limit,
                                     initial_active+claimed_models,model_cap)
            if admission is not None:
                # Signal only work left after this transaction's claims. The
                # signal neither competes for priority nor reserves a slot.
                key=next((k for p,*_,ready in batches if p.elastic for k,resources,_ in ready
                          if k not in taken and busy.isdisjoint(resources)),None)
                if key is not None:
                    c.execute("INSERT OR REPLACE INTO flow_model_demand VALUES(?,?,?)",(admission.owner,key,expires))
                else:
                    c.execute("DELETE FROM flow_model_demand WHERE owner=?",(admission.owner,))
                admission.observe_wait(key is not None and active+len(selected)>=limit,expires-now)
            return selected

        if amount<=0:return publish([])
        room=limit-active
        # Work admitted before a service incident may still be draining.
        # Reserve one real pending request per recovery epoch, without
        # waiting for older, longer reviews to exit. Keep the global cap.
        held=set(tuple(r) for r in c.execute('SELECT window,epoch FROM flow_probe'))
        trial={}
        for p in pools:
            w=windows[id(p.window)]
            if w.get('failures') and w['until']<=now:
                trial[p]=(str(p.window.directory.resolve()),w['epoch'])
        # A local completion releases a lease, not necessarily the memory
        # and thread budget of a model. Observe every foreground's vote.
        model_cap=model_limit(c,now,limit)
        def ceiling(p):
            if p in trial:
                return min(model_cap,initial_active+int(trial[p] not in held))
            return remote_limit(windows[id(p.window)],now,model_cap)
        initial_active=remote_active
        claimed_models=0
        choices=[]
        priority_local=set()
        quota={}
        for p,rows,edges,order,running,ready in batches:
            quota[p]=(limit if p.elastic else p.parallel)-running
            if quota[p]<=0:continue
            start=len(choices)
            releases=unlock_count(c,p.run_id)
            priority=rank(rows,edges,order,now,releases)
            for k,resources,remote in ready:
                choices.append((priority(k),k,p,resources,rows,edges,remote))
            if (room<=1 and remote_active>=limit-1) or (limit>LIMIT and active>=LIMIT and room>0):
                head=progress_head([(r[0],r[1],r[6]) for r in choices[start:]],rows,edges,now,releases)
                if head:
                    priority_local.add(head[0])
                    for i in range(start,len(choices)):
                        if choices[i][1]==head[0]:
                            choices[i]=(head[1],*choices[i][1:])
                            break
        # Publish only runnable heads. Offers from a different foreground
        # controller expire quickly if it disappears. They never own a lease.
        choices.sort(key=lambda v:(v[0],v[1]))
        counts=dict(quota)
        offers=[]
        seen=set()
        projected=remote_active
        for pr,key,p,resources,rows,edges,remote in choices:
            if counts[p]<=0 or not seen.isdisjoint(resources):continue
            if remote:
                if ceiling(p)<=projected:continue
                projected+=1
            seen.update(resources)
            offers.append((key,encode(pr),int(remote),expires))
            counts[p]-=1
            if len(offers)>=min(amount,limit):break
        external=list(c.execute("""SELECT o.id,o.priority,o.remote,n.resources FROM flow_offer o
             JOIN flow_node n USING(id) JOIN job j USING(id) JOIN flow_run r ON r.name=n.run
             WHERE r.state='open' AND j.state='ready' AND n.due<=?""",(now,)))
        c.executemany('INSERT OR REPLACE INTO flow_offer VALUES(?,?,?,?)',offers)
        if room<=0:return publish([])
        for row in external:
            choices.append((tuple(json.loads(row[1])),row[0],None,json.loads(row[3]),None,None,bool(row[2])))
        selected=[]
        offered_resources=set()
        for _,key,p,resources,rows,edges,remote in sorted(choices,key=lambda v:(v[0],v[1])):
            if not busy.isdisjoint(resources) or (p and quota[p]<=0):
                if p is not None:
                    reason=('priority' if not offered_resources.isdisjoint(resources)
                            else 'writer' if not busy.isdisjoint(resources) else 'width')
                    observations[key]=(None,rows[key]['attempt']+1,reason)
                continue
            # Shared offers arbitrate the base seats. Extra seats are borrowed
            # only for this foreground's eligible model calls. A fixed controller
            # cannot claim them, even if it keeps publishing higher priority work.
            # Preserve one base slot for a stalled prerequisite even if
            # previously admitted model calls already fill the base seats.
            if room<=limit-LIMIT and (p is None or not p.elastic):
                if key not in priority_local or limit-room-remote_active>=LIMIT:
                    if p is not None:
                        reason='width' if active+len(selected)>=LIMIT else 'priority'
                        observations[key]=(None,rows[key]['attempt']+1,reason)
                    continue
                priority_local.clear()
            if remote:
                cap=ceiling(p or pools[0])
                if remote_active>=cap:
                    if p is not None:
                        reason=('priority' if initial_active+claimed_models<cap else
                                'provider' if cap<model_cap else 'model_capacity')
                        observations[key]=(None,rows[key]['attempt']+1,reason)
                    continue
                remote_active+=1
            if p is not None:
                task=p._bind(c,key,rows,edges,until=until,allowance=limit if remote else LIMIT)
                if task is None:break
                selected.append((p,task))
                claimed_models+=int(remote)
                if remote and p in trial:
                    c.execute('INSERT INTO flow_probe VALUES(?,?,?)',(key,*trial[p]))
                    held.add(trial[p])
                c.execute('DELETE FROM flow_offer WHERE id=?',(key,))
                quota[p]-=1
            else:
                offered_resources.update(resources)
            busy.update(resources)
            room-=1
            if room<=0 or len(selected)>=amount:break
        return publish(selected)


class Fleet:
    """Foreground supervision. The controller only supplies named, versioned action sets."""
    def __init__(self,pools,*,parallel=LIMIT):
        if not 1<=parallel<=LIMIT:raise ValueError('invalid concurrency')
        self.parallel=parallel
        self.admission=None
        self.pools=[]
        self.signal=threading.Event()
        self.mutex=threading.Lock()
        for p in pools:self.attach(p)

    def attach(self,p):
        with self.mutex:
            if any(q.db!=p.db or q.run_id==p.run_id for q in self.pools):
                raise ValueError('invalid or repeated run')
            self.pools.append(p)
            p.wake=self.signal
            self.signal.set()

    def _snapshot(self):
        with self.mutex:return list(self.pools)

    def states(self):
        return {p.run_id:p.states() for p in self._snapshot()}

    def pending(self):
        members=self._snapshot()
        if not members:return False
        with members[0].transaction() as c:
            names=tuple(p.run_id for p in members if not requirements(c,p.run_id))
            if not names:return False
            marks=','.join('?' for _ in names)
            return c.execute(f"""SELECT 1 FROM job j JOIN flow_node n ON j.id=n.id
              JOIN flow_run f ON n.run=f.name WHERE f.name IN ({marks})
              AND f.state='open' AND j.state IN ('ready','waiting','running') LIMIT 1""",names).fetchone() is not None

    def run(self,*,stay=False,until=None,refresh=None,interval=1):
        if self.admission is not None and self.parallel != LIMIT:
            raise ValueError('adaptive capacity requires the default fleet width')
        try:
            return self._serve(stay,until,refresh,interval)
        finally:
            pools=self._snapshot()
            if self.admission is not None and pools:self.admission.close(pools[0])

    def _serve(self,stay,until,refresh,interval):
        pending=set()
        publish=0
        idle=.025
        width=self.parallel if self.admission is None else self.admission.width
        with ThreadPoolExecutor(max_workers=width) as workers:
            while True:
                self.signal.clear()
                now=time.time()
                ended=until is not None and now>=until
                if not ended and refresh and now>=publish:
                    refresh(self)
                    now=time.time()
                    publish=now+max(.1,interval)
                    ended=until is not None and now>=until
                if not ended:
                    batch=claim_group(self._snapshot(),width-len(pending),until=until,
                                      **({'admission':self.admission} if self.admission is not None else {}))
                    for p,task in batch:
                        pending.add(workers.submit(p._execute,task))
                if pending:
                    idle=.025
                    done,pending=wait(pending,timeout=.25,return_when=FIRST_COMPLETED)
                    for f in done:f.result()
                    continue
                if ended or (not stay and not self.pending()):
                    if not ended and self.signal.is_set():continue
                    return self.states()
                # A disconnected provider should not continuously scan the entire DAG.
                self.signal.wait(min(idle, max(0,until-time.time()) if until else idle))
                idle=min(.6,idle*2)
