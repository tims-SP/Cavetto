from concurrent.futures import ThreadPoolExecutor
import tempfile, threading, time, unittest
from pathlib import Path
from unittest.mock import patch
import ready
from ready import Job, Pool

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

if __name__=='__main__': unittest.main()
