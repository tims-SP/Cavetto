"""On-demand queue for local Cavetto iterations. Commands come only from the controller."""
from __future__ import annotations
from contextlib import contextmanager
from dataclasses import dataclass, replace
import concurrent.futures, json, sqlite3, threading, time, uuid, sys, hashlib
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import admission_log
from capacity import (LIMIT, TTL, WINDOW, ProviderPaused, current as admission_limit, install_votes,
                      model_allowance, model_limit, remote_limit)


class _Withdrawn(Exception):
    """Capacity changed before a reserved call could take its file lock."""


def open_queue(path, **options):
    """Retry a short-lived open error only. No SQL or user callback is retried."""
    started=time.monotonic()
    for wait in (0.05,0.15,0.4,None):
        try:
            return sqlite3.connect(path,timeout=45,**options)
        except sqlite3.OperationalError as exc:
            code=getattr(exc,'sqlite_errorcode',0)
            if (wait is None or not isinstance(code,int) or (code & 255) not in
                (sqlite3.SQLITE_CANTOPEN,sqlite3.SQLITE_BUSY) or time.monotonic()-started>1):
                raise
            time.sleep(wait)


@dataclass(frozen=True)
class Job:
    key: str
    role: str
    fn: object
    priority: int = 0
    after: tuple = ()
    writes: tuple = ()
    attempts: int = 2
    version: str = ''
    # Admission metadata only. Keep completed jobs and attempt identities stable.
    remote: bool = False

    def identity(self):
        data = [self.role, self.priority, self.after, self.writes, self.attempts, self.version]
        return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


class Pool:
    def __init__(self, db, jobs, lease=300, *, admission=None, limit=None):
        if limit is not None and (type(limit) is not int or not 1 <= limit <= LIMIT):
            raise ValueError("invalid worker limit")
        self._limit = LIMIT if limit is None else limit
        self._admission = admission if limit is None and jobs and all(j.remote for j in jobs) else None
        self.db = Path(db)
        self.db.parent.mkdir(exist_ok=True, parents=True)
        self.lease = lease
        self.halted = threading.Event()
        self.jobs = {j.key: j for j in jobs}
        self._batch = admission_log.batch_id(self.jobs)
        if len(self.jobs) != len(jobs) or lease <= 0:
            raise ValueError("duplicate job or invalid lease")
        seen = set()
        while len(seen) < len(self.jobs):
            ready = {j.key for j in jobs if set(j.after) <= seen} - seen
            if not ready:
                raise ValueError("missing prerequisite or cycle")
            seen.update(ready)
        with self.transaction() as c:
            c.execute("""CREATE TABLE IF NOT EXISTS job
                (id TEXT PRIMARY KEY, role TEXT, spec TEXT, state TEXT, attempt INTEGER, token TEXT,
                 until_time REAL, result TEXT, priority INTEGER)""")
            c.execute("CREATE TABLE IF NOT EXISTS event(at REAL, id TEXT, attempt INTEGER, state TEXT, note TEXT)")
            c.execute("CREATE TABLE IF NOT EXISTS writer(resource TEXT PRIMARY KEY, id TEXT)")
            c.execute("CREATE TABLE IF NOT EXISTS flow_remote(id TEXT PRIMARY KEY)")
            c.execute("CREATE TABLE IF NOT EXISTS flow_model_limit(owner TEXT PRIMARY KEY, slots INTEGER NOT NULL)")
            admission_log.install(c)
            if self._admission is not None:
                install_votes(c)
            c.execute("""CREATE TRIGGER IF NOT EXISTS release_remote AFTER UPDATE OF state ON job
                       WHEN OLD.state='running' AND NEW.state<>'running'
                       BEGIN DELETE FROM flow_remote WHERE id=OLD.id; END""")
            # Workers from other batches need the persisted attempt budget to
            # recover an expired lease even if the original process disappeared.
            c.execute("CREATE TABLE IF NOT EXISTS budget(id TEXT PRIMARY KEY, attempts INTEGER NOT NULL)")
            for j in jobs:
                if not j.key or j.attempts < 1 or len(set(j.writes))!=len(j.writes):
                    raise ValueError("invalid job")
                inserted=c.execute("INSERT OR IGNORE INTO job VALUES(?,?,?,'ready',0,NULL,NULL,NULL,?)",
                                   (j.key,j.role,j.identity(),j.priority)).rowcount
                spec,state,n=c.execute("SELECT spec,state,attempt FROM job WHERE id=?", (j.key,)).fetchone()
                if spec!=j.identity():
                    raise ValueError("changed specification requires fresh task id: "+j.key)
                if not inserted and state=='ready':
                    admission_log.rebind(c,j.key,self._batch,n+1,time.time())
                c.execute("INSERT OR REPLACE INTO budget VALUES(?,?)", (j.key,j.attempts))

    @contextmanager
    def transaction(self):
        c = open_queue(self.db, isolation_level=None)
        c.row_factory=sqlite3.Row
        try:
            c.execute("BEGIN IMMEDIATE")
            yield c
            c.commit()
        finally:
            c.close()

    def mark(self,c,key,attempt,state,note):
        c.execute("INSERT INTO event VALUES (?,?,?,?,?)", (time.time(),key,attempt,state,note))

    def expire(self,c,now):
        for row in c.execute("""SELECT job.id,attempt,budget.attempts FROM job
                  LEFT JOIN budget ON job.id=budget.id
                  WHERE state='running' AND until_time<=?""", (now,)).fetchall():
            key=row['id']
            # An older unknown specification cannot be retried automatically.
            state='ready' if row['attempt']<(row['attempts'] or 0) else 'blocked'
            c.execute("DELETE FROM writer WHERE id=?",(key,))
            c.execute("UPDATE job SET state=?, token=NULL, until_time=NULL WHERE id=?",(state,key))
            self.mark(c,key,row['attempt'],state,'lease expired')

    def reserve(self,c,j,attempt,now):
        token=uuid.uuid4().hex
        n=attempt+1
        c.execute("UPDATE job SET state='running', attempt=?, token=?, until_time=? WHERE id=?",
                  (n, token,now+self.lease,j.key))
        c.executemany("INSERT INTO writer VALUES(?,?)",[(f,j.key) for f in j.writes])
        self.mark(c,j.key,n,'running',j.role)
        if j.remote:
            c.execute("INSERT INTO flow_remote VALUES(?)", (j.key,))
        return j,n,token

    def _bind_model(self, claim, allowance):
        job, attempt, token = claim

        def validate():
            with self.transaction() as c:
                now=time.time()
                if not c.execute("SELECT 1 FROM job WHERE id=? AND token=? AND state='running' AND until_time>?",
                                 (job.key, token, now)).fetchone():
                    raise _Withdrawn("stale lease")
                if allowance > model_limit(c, now, admission_limit(c, now)):
                    raise _Withdrawn("reduced model allowance")

        def invoke(n):
            validate()
            with model_allowance(allowance, validate):
                return job.fn(n)

        return replace(job, fn=invoke), attempt, token

    def claim(self):
        controller = self._admission
        if controller is not None:
            controller.poll()
            window = WINDOW.status()
        with self.transaction() as c:
            if self.halted.is_set():
                return
            now=time.time()
            self.expire(c,now)
            states=dict(c.execute("SELECT id,state FROM job"))
            # Keep failed dependencies visible even when another job completes
            # later. A blocked edge cannot turn into an unexplainable ready row.
            blocked = {k for k in self.jobs if states[k]=='blocked'}
            while blocked:
                changed = set()
                for j in self.jobs.values():
                    failed = sorted(set(j.after) & blocked)
                    if not failed or states[j.key]!='ready':
                        continue
                    detail = json.dumps({"reason":"blocked prerequisite", "after":failed})
                    c.execute("UPDATE job SET state='blocked',result=? WHERE id=?", (detail,j.key))
                    attempt=c.execute("SELECT attempt FROM job WHERE id=?", (j.key,)).fetchone()[0]
                    self.mark(c,j.key,attempt,'blocked',detail)
                    states[j.key]='blocked'
                    changed.add(j.key)
                blocked = changed
            busy={r[0] for r in c.execute("SELECT resource FROM writer")}
            active=sum(v=='running' for v in states.values())
            models=c.execute("SELECT count(*) FROM flow_remote").fetchone()[0]
            total=admission_limit(c,now)
            if controller is None:
                total=min(LIMIT,total)
            cap=model_limit(c,now,total)
            full=self._limit<LIMIT and sum(states[k]=='running' for k in self.jobs)>=self._limit
            entries={}
            following=voted=False

            def publish(claim=None, *, waiting=False):
                if controller is not None:
                    controller.observe_wait(waiting, TTL, voted=voted)
                admission_log.record(c,now,entries,controller,active+int(claim is not None),total,
                                     models+int(claim is not None and claim[0].remote),cap,
                                     following=following)
                return claim

            for row in c.execute("SELECT id,attempt FROM job WHERE state='ready' ORDER BY priority, rowid"):
                j=self.jobs.get(row['id'])
                if not j:
                    continue
                n=row['attempt']+1
                if set(j.writes) & busy:
                    entries[j.key]=(self._batch,n,'writer')
                    continue
                if not all(states[k]=='done' for k in j.after):
                    entries[j.key]=(self._batch,n,'dependency')
                    continue
                if controller is None:
                    if active>=total or full:
                        entries[j.key]=(self._batch,n,'capacity' if active>=total else 'width')
                        return publish()
                    if j.remote and models>=cap:
                        entries[j.key]=(self._batch,n,'model_capacity')
                        continue
                    entries[j.key]=(self._batch,n,'claimed')
                    return publish(self.reserve(c,j,row['attempt'],now))
                if window['until']>now:
                    self.halted.set()
                    entries[j.key]=(self._batch,n,admission_log.provider_gate(window))
                    return publish()
                # A fresh sampler would vote the shared budget back down to
                # the baseline. Follow a live controller until its vote lapses.
                following=not controller.started and c.execute(
                        "SELECT 1 FROM flow_capacity WHERE expires>? AND expires<=? LIMIT 1",
                        (now,now+TTL)).fetchone() is not None
                if not following:
                    total=controller.decide(c,now,active,models,[window],waiting=True)
                    voted=True
                    cap=model_limit(c,now,total)
                allowance=remote_limit(window,now,cap)
                if active>=total or models>=allowance:
                    reason=('capacity' if active>=total else
                            'provider' if allowance<cap else 'model_capacity')
                    entries[j.key]=(self._batch,n,reason)
                    return publish(waiting=active>=total)
                entries[j.key]=(self._batch,n,'claimed')
                return publish(self._bind_model(self.reserve(c,j,row['attempt'],now),allowance))
            return publish()

    def renew(self,token):
        with self.transaction() as c:
            now=time.time()
            return c.execute("UPDATE job SET until_time=? WHERE token=? AND state='running' AND until_time>?",
                             (now+self.lease,token,now)).rowcount==1

    def finish(self,claim,value,ok=True):
        j,n,token=claim
        raw=json.dumps(value,ensure_ascii=False)
        state='done' if ok else ('ready' if n<j.attempts else 'blocked')
        with self.transaction() as c:
            count=c.execute("""UPDATE job SET state=?, token=NULL, until_time=NULL, result=?
                           WHERE id=? AND token=? AND state='running' AND until_time>?""",
                           (state,raw,j.key,token,time.time())).rowcount
            if count!=1:
                return False
            c.execute("DELETE FROM writer WHERE id=?",(j.key,))
            self.mark(c,j.key,n,state,raw[:500])
        return True

    def states(self):
        with self.transaction() as c:
            return {k:v for k,v in c.execute("SELECT id,state FROM job") if k in self.jobs}

    def defer(self,claim,reason):
        # The shared window may open on the same call that exhausted a job's
        # deadline. Count that attempt without charging throttles or probes.
        if getattr(reason,'job_timeout',False):
            return self.finish(claim,dict(type='TimeoutExpired',reason='TimeoutExpired'),False)
        j,n,token=claim
        with self.transaction() as c:
            count=c.execute("""UPDATE job SET state='ready',attempt=attempt-1,
                         token=NULL,until_time=NULL WHERE id=? AND token=?
                         AND state='running' AND until_time>?""",(j.key,token,time.time())).rowcount
            if count!=1:
                return False
            c.execute("DELETE FROM writer WHERE id=?",(j.key,))
            self.mark(c,j.key,n,'ready',str(reason))
        return True

    def _execute(self, claim):
        j,n,token=claim
        stop=threading.Event()
        def heartbeat():
            while not stop.wait(self.lease/3):
                if not self.renew(token):
                    return
        beat=threading.Thread(target=heartbeat,daemon=True)
        beat.start()
        try:
            try:
                value=j.fn(n)
                json.dumps(value)
            except _Withdrawn as exc:
                self.defer(claim,exc)
            except ProviderPaused as exc:
                # Fence the dispatcher before making this same job visible
                # again. It may still be filling slots, not waiting on futures.
                self.halted.set()
                self.defer(claim,exc)
                return 'paused'
            except Exception as exc:
                self.finish(claim,{"type":type(exc).__name__,"reason":str(exc)[:280]},False)
            else:
                self.finish(claim,value)
        finally:
            stop.set()
            beat.join()

    def run(self):
        if not self.jobs:
            return {}
        self.halted.clear()
        try:
            return self._dispatch()
        finally:
            if self._admission is not None:
                self._admission.close(self)

    def _dispatch(self):
        # Only the dispatcher waits for readiness. A single root can unlock
        # an entire dependency layer without permanently retiring idle workers.
        capacity = min(len(self.jobs), self._admission.width if self._admission is not None else self._limit)
        pending = set()
        paused = False
        signal = threading.Event()
        interval = min(0.25, self.lease/3)
        with concurrent.futures.ThreadPoolExecutor(max_workers=capacity) as executor:
            while True:
                while not paused and len(pending) < capacity:
                    claim = self.claim()
                    if claim is None:
                        break
                    pending.add(executor.submit(self._execute,claim))
                if pending:
                    done,pending=concurrent.futures.wait(
                        pending, timeout=interval if len(pending)<capacity else None,
                        return_when=concurrent.futures.FIRST_COMPLETED)
                    for future in done:
                        if future.result() == 'paused':
                            paused = True
                    continue
                states=self.states()
                if paused or self.halted.is_set() or all(s in ('done','blocked') for s in states.values()):
                    return states
                # Other processes may own a shared write target or lease.
                signal.wait(interval)
