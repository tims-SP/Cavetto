from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import tempfile, threading, time, unittest
from pathlib import Path
from unittest.mock import patch
import ready
from ready import Job, Pool
import capacity
from capacity import LIMIT
from flow.adaptive import Admission

class Pickup(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.db = Path(t.name) / 'jobs.db'

    def test_shared_pressure_blocks_new_leases_but_expired_votes_do_not(self):
        pool = Pool(self.db, [Job(name, 'review', lambda n: n) for name in 'abc'])
        with pool.transaction() as c:
            c.execute('CREATE TABLE flow_capacity(owner TEXT, target INTEGER, expires REAL)')
            c.execute('INSERT INTO flow_capacity VALUES(?,?,?)', ('controller', 0, time.time()+10))
        self.assertIsNone(pool.claim())
        with pool.transaction() as c:
            c.execute('UPDATE flow_capacity SET target=1')
        self.assertIsNotNone(pool.claim())
        self.assertIsNone(pool.claim())
        with pool.transaction() as c:
            c.execute('UPDATE flow_capacity SET expires=0')
        self.assertIsNotNone(pool.claim())

    def test_parallel_refill_after_dependency_and_once_only_join(self):
        joined = []
        gate = threading.Barrier(3, timeout=1)
        def unit(n):
            gate.wait()
            joined.append(n)
        def check(n):
            if sorted(joined) != [1,1,1]: raise AssertionError('premature join')
            return 'reviewed'
        def slow(n):
            time.sleep(.07)
            return 'built'
        jobs = [Job('base','compile',slow), *[Job(x,'test',unit,after=('base',),attempts=1) for x in 'abc'],
                Job('check','review',check,after=tuple('abc'))]
        self.assertEqual(set(Pool(self.db,jobs).run().values()), {'done'})
        self.assertEqual(set(Pool(self.db,jobs).run().values()), {'done'})
        self.assertEqual(joined,[1,1,1])

    def test_expired_claim_recovers_lock_and_refuses_old_output(self):
        p=Pool(self.db,[Job('a','edit',str,writes=('doc',))])
        with patch('ready.time.time',return_value=30):
            old=p.claim()
        other=Pool(self.db,[Job('b','edit',str,writes=('doc',))])
        fresh=other.claim()
        self.assertIsNotNone(fresh)
        self.assertFalse(p.renew(old[-1]))
        self.assertFalse(p.finish(old, 'late result'))
        self.assertIsNone(p.claim())
        self.assertTrue(other.finish(fresh, 'published'))
        new=p.claim()
        self.assertEqual(new[1],2)
        self.assertTrue(p.finish(new, 'current'))
        self.assertTrue(all(x=='done' for x in p.run().values()))

    def test_failed_prerequisite_blocks_only_dependents(self):
        called=[]
        def fail(n):
            called.append(n)
            raise ValueError('failed check')
        p=Pool(self.db,[Job('failed','develop',fail),
            Job('dependent','review',str,after=('failed',)),
            Job('finish','deliver',str,after=('dependent',)),
            Job('trusted','test',str)])
        self.assertEqual(p.run(),{'failed':'blocked','dependent':'blocked','finish':'blocked','trusted':'done'})
        self.assertEqual(called,[1,2])

    def test_priority_single_writer_different_pools(self):
        called=[]
        guard=threading.Lock()
        def work(n):
            self.assertTrue(guard.acquire(blocking=False))
            try: time.sleep(.05);called.append(n)
            finally: guard.release()
        def run(name):
            return Pool(self.db,[Job(name,'edit',work,writes=('doc',),attempts=1)]).run()
        with ThreadPoolExecutor(max_workers=2) as ex: result=list(ex.map(run,'ab'))
        self.assertEqual(result,[{'a':'done'},{'b':'done'}])
        self.assertEqual(called,[1,1])
        q=Pool(self.db,[Job('c','read',str,priority=5),Job('d','read',str,priority=1)])
        self.assertEqual(q.claim()[0].key,'d')

    def test_bounded_concurrency_retries_and_capacity(self):
        lock=threading.Lock(); running=0; peak=0; calls=[]
        # Hold the first wave until all slots are occupied, even on a busy runner.
        full=threading.Event()
        def work(n):
            nonlocal running,peak
            with lock:
                running+=1; peak=max(peak,running)
                calls.append(n)
                if running==3: full.set()
            try:
                self.assertTrue(full.wait(timeout=5))
                if n==1: raise ValueError('red')
                return 'ok'
            finally:
                with lock: running-=1
        with patch.object(ready,'LIMIT',3):
            jobs=[Job(str(i),'test',work) for i in range(9)]
            self.assertEqual(set(Pool(self.db,jobs).run().values()),{'done'})
        self.assertEqual(sorted(calls),[1]*9+[2]*9)
        self.assertEqual(peak,3)

    def test_cycles_duplicates_and_stale_versions_are_rejected(self):
        with self.assertRaises(ValueError):Pool(self.db,[Job('a','x',str,after=('b',))])
        with self.assertRaises(ValueError):Pool(self.db,[Job('a','x',str,after=('b',)),Job('b','x',str,after=('a',))])
        with self.assertRaises(ValueError):Pool(self.db,[Job('a','x',str)]*2)
        Pool(self.db,[Job('a','x',str,version='one')])
        with self.assertRaises(ValueError):Pool(self.db,[Job('a','x',str,version='two')])
        self.assertEqual(Pool(self.db,[]).run(),{})

class ElasticPickup(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        root = Path(t.name)
        self.db = root/'jobs.db'
        self.enterContext(patch.object(capacity, 'ROOT', root))
        self.enterContext(patch.object(ready, 'WINDOW', capacity.ProviderWindow(root/'window')))
        self.now = 0
        self.control = Admission(self, clock=lambda: self.now)
        self.addCleanup(self.close)

    def read(self, now):
        return .2, 8 << 30

    def close(self):
        if self.control.started:
            self.control.close(self.pool)

    def queue(self, count, fn=str, **options):
        jobs = [Job(str(i), 'read', fn, remote=True, writes=(str(i),)) for i in range(count)]
        self.pool = Pool(self.db, jobs, admission=self.control, **options)
        return self.pool

    def vote(self, total, models, seconds=10):
        with self.pool.transaction() as c:
            c.execute("INSERT OR REPLACE INTO flow_capacity VALUES('peer',?,?)", (total, time.time()+seconds))
            c.execute("INSERT OR REPLACE INTO flow_model_limit VALUES('peer',?)", (models,))

    def test_ordinary_pool_records_a_peer_wait_without_claiming_its_pressure_cause(self):
        pool = self.queue(2)
        self.vote(1, 1)
        first = pool.claim()
        self.assertIsNotNone(first)
        self.assertIsNone(pool.claim())
        self.now += 2
        self.assertTrue(pool.finish(first, {}))
        self.assertIsNotNone(pool.claim())
        self.assertEqual(self.control.summary()['wait_at_capacity_seconds'], 2)
        self.assertFalse(self.control.started)
        with pool.transaction() as c:
            rows = [tuple(r) for r in c.execute(
                "SELECT reason,vote,count(*) FROM flow_admission GROUP BY reason,vote ORDER BY reason")]
        self.assertEqual(rows, [('capacity', 'peer', 1), ('claimed', 'peer', 2)])

    def test_recovery_probe_respects_zero_model_budget(self):
        pool = self.queue(1)
        self.vote(LIMIT, 0)
        with patch.object(ready.WINDOW, 'status', return_value={'until':0, 'failures':1}):
            self.assertIsNone(pool.claim())
        with pool.transaction() as c:
            self.assertFalse(c.execute("SELECT 1 FROM event").fetchone())
            self.assertEqual(tuple(c.execute("SELECT reason,vote,model_cap FROM flow_admission").fetchone()),
                             ('model_capacity', 'peer', 0))

    def test_peer_room_reaches_the_file_lock_without_a_competing_startup_vote(self):
        slots = []
        def call(n):
            with capacity.worker_slot() as slot:
                slots.append(slot)
        pool = self.queue(LIMIT+4, call)
        self.vote(LIMIT+8, LIMIT+1)
        claims = [pool.claim() for _ in range(LIMIT+1)]
        self.assertTrue(all(claims))
        self.assertIsNone(pool.claim())
        self.assertFalse(self.control.started)
        with ExitStack() as stack:
            for _ in range(LIMIT):
                stack.enter_context(capacity.worker_slot())
            with patch.object(capacity.time, 'sleep', side_effect=AssertionError('unexpected wait')):
                pool._execute(claims[-1])
        self.assertEqual(slots, [LIMIT])
        self.assertEqual(capacity._allowance.get(), LIMIT)
        self.vote(LIMIT+8, LIMIT+1, -1)
        self.assertIsNone(pool.claim())

    def test_lock_rechecks_the_vote_and_lease_before_sending(self):
        calls = []
        def call(n):
            with capacity.worker_slot():
                calls.append(n)
        pool = self.queue(1, call)
        self.vote(LIMIT+4, LIMIT+4)
        claim = pool.claim()
        acquire = capacity._claim_slot
        def lower(*args):
            self.vote(LIMIT+4, 1)
            return acquire(*args)
        with patch.object(capacity, '_claim_slot', lower):
            pool._execute(claim)
        self.assertEqual(pool.states(), {'0':'ready'})
        retry = pool.claim()
        self.assertEqual(retry[1], 1)
        with pool.transaction() as c:
            c.execute("UPDATE job SET until_time=0")
        pool._execute(retry)
        self.assertEqual(calls, [])
        self.assertEqual(pool.run(), {'0':'done'})
        self.assertEqual(calls, [2])

    def test_standalone_needs_two_samples_then_closes_both_votes(self):
        pool = self.queue(LIMIT+1)
        self.assertTrue(all(pool.claim() for _ in range(LIMIT)))
        self.now += capacity.INTERVAL
        self.assertIsNone(pool.claim())
        self.now += capacity.INTERVAL
        self.assertIsNotNone(pool.claim())
        self.assertTrue(self.control.started)
        self.close()
        with pool.transaction() as c:
            self.assertFalse(c.execute("SELECT 1 FROM flow_capacity").fetchone())
            self.assertFalse(c.execute("SELECT 1 FROM flow_model_limit").fetchone())

    def test_dispatcher_grows_only_for_default_model_jobs(self):
        gate = threading.Barrier(3,timeout=3)
        with patch.object(ready,'LIMIT',2):
            pool = self.queue(3,lambda n:gate.wait())
            self.vote(3,3)
            self.assertEqual(set(pool.run().values()),{'done'})
            jobs=[Job('a','read',str,remote=True),Job('b','read',str,remote=True),Job('c','local',str)]
            mixed=Pool(self.db,jobs,admission=self.control)
            capped=Pool(self.db,jobs[:2],admission=self.control,limit=1)
            self.assertIsNotNone(capped.claim())
            self.assertIsNone(capped.claim())
            self.assertIsNotNone(mixed.claim())
            self.assertIsNone(mixed.claim())

    def test_lost_peer_and_paused_window_leave_no_standalone_votes(self):
        pool = self.queue(1)
        self.vote(LIMIT+4, LIMIT+4, seconds=capacity.TTL+60)
        with patch.object(ready.WINDOW, 'status', return_value={'until':time.time()+30}):
            self.assertEqual(pool.run(), {'0':'ready'})
        with patch.object(pool, 'reserve', side_effect=RuntimeError('reservation failed')):
            with self.assertRaisesRegex(RuntimeError, 'reservation failed'):
                pool.run()
        self.assertFalse(self.control.started)
        with pool.transaction() as c:
            self.assertFalse(c.execute("SELECT 1 FROM flow_capacity WHERE owner<> 'peer'").fetchone())
            self.assertFalse(c.execute("SELECT 1 FROM flow_model_limit WHERE owner<> 'peer'").fetchone())
        self.assertEqual(pool.run(), {'0':'done'})

if __name__=='__main__': unittest.main()
