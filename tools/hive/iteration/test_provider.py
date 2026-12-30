"""No network, real workers and independent lease contention."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json, sqlite3, tempfile, unittest
from unittest.mock import patch

from ready import Job, Pool
from capacity import ProviderPaused, ProviderWindow, suggested_delay

class RateLimitTests(unittest.TestCase):
    def test_refill_cannot_claim_a_deferred_job_before_future_returns(self):
        db = self.root / 'race.sqlite'
        def stop(n):
            raise ProviderPaused(200)
        job = Job('only', 'review', stop, attempts=1)
        p = Pool(db, [job])
        original = p.defer
        refused = []
        def immediate_refill(claim, reason):
            original(claim, reason)
            refused.append(p.claim())
        p.defer = immediate_refill
        self.assertEqual(p._execute(p.claim()), 'paused')
        self.assertEqual(refused, [None])
        self.assertEqual(p.states(), {'only': 'ready'})

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.window = ProviderWindow(self.root)

    def test_parallel_failure_advances_once_and_only_one_probe_can_reopen(self):
        tickets = [self.window.enter(0) for _ in range(20)]
        def fail(ticket):
            return ProviderWindow(self.root).limited(ticket, 1)
        with ThreadPoolExecutor(max_workers=20) as workers:
            deadlines = list(workers.map(fail,tickets))
        self.assertEqual(set(deadlines), {61})
        self.window.success(tickets[1])
        with self.assertRaises(ProviderPaused):
            self.window.enter(30)
        def try_probe(_):
            try:
                return ProviderWindow(self.root).enter(61)
            except ProviderPaused:
                return None
        with ThreadPoolExecutor(max_workers=20) as workers:
            probes = [p for p in workers.map(try_probe,range(20)) if p is not None]
        self.assertEqual(len(probes),1)
        self.assertEqual(self.window.limited(probes[0],65),185)
        fresh = self.window.enter(185)
        self.window.success(probes[0])
        with self.assertRaises(ProviderPaused):
            self.window.enter(186)
        self.window.success(fresh)
        self.assertEqual(self.window.status()['failures'],0)
        for _ in range(20):
            self.window.enter(187)

    def test_probe_crash_and_retry_after(self):
        self.assertIsNone(suggested_delay("HTTP 429, account 2025"))
        self.assertEqual(suggested_delay("Retry-After: 712"),712)
        self.assertEqual(suggested_delay("rate limit resets in 2h 16m 5s"),8165)
        deadline = self.window.limited(self.window.enter(1),5,712)
        self.assertEqual(deadline,717)
        failed = self.window.enter(deadline)
        replacement = self.window.enter(deadline+500)
        self.window.success(failed)
        with self.assertRaises(ProviderPaused):
            self.window.enter(deadline+501)
        self.window.success(replacement)
        self.assertEqual(self.window.status()['failures'],0)

    def test_refused_job_returns_lease_and_attempt_without_hiding_failure(self):
        calls = []
        def run(attempt):
            calls.append(attempt)
            if len(calls)==1:
                raise ProviderPaused(200)
            return 'passed'
        jobs = [Job('one','test',run,writes=('slot',),attempts=1),
                Job('two','review',str,after=('one',))]
        db = self.root / 'queue.sqlite'
        self.assertEqual(Pool(db,jobs).run(), {'one':'ready','two':'ready'})
        with sqlite3.connect(db) as c:
            self.assertEqual(c.execute('SELECT count(*) FROM writer').fetchone()[0],0)
            self.assertEqual(c.execute("SELECT attempt FROM job WHERE id='one'").fetchone()[0],0)
            self.assertIn('429', c.execute("SELECT note FROM event ORDER BY rowid DESC LIMIT 1").fetchone()[0])
        self.assertEqual(Pool(db,jobs).run(),{'one':'done','two':'done'})
        self.assertEqual(calls,[1,1])

    def test_engine_gates_other_jobs_and_never_writes_provider_output(self):
        import agents, engine, capacity
        log = self.root / 'attempt.json'
        with patch.object(capacity,'WINDOW',self.window), patch.object(engine,'run',return_value=(1,'','429 rate limit, Retry-After: 835; SHOULD_NOT_PERSIST')) as launch:
            for _ in range(3):
                with self.assertRaises(ProviderPaused):
                    engine.provider_call(self.root,'tiny',log,'review')
            self.assertEqual(launch.call_count,1)
        self.assertFalse(log.exists())
        self.assertEqual(self.window.status()['failures'],1)
        for item in self.root.iterdir():
            if item.is_file():
                self.assertNotIn(b'SHOULD_NOT_PERSIST',item.read_bytes())

if __name__ == '__main__':
    unittest.main()
