"""Real queue transactions and file locks. No model or product calls."""
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from pathlib import Path
from tempfile import TemporaryDirectory
import threading
import unittest
from unittest.mock import patch

from graph import Action, Fleet, Flow, Result, Spec, claim_group
import capacity
from adaptive import Admission, current
from capacity import ADAPTIVE_MAX, LIMIT, ProviderWindow


class Feed:
    def __init__(self):
        self.value = (0.4, 3 << 30)
        self.now = 0

    def read(self, now):
        return self.value


class DynamicTests(unittest.TestCase):
    def setUp(self):
        space = TemporaryDirectory()
        self.addCleanup(space.cleanup)
        self.home = Path(space.name)
        self.window = ProviderWindow(self.home)
        self.db = self.home / 'jobs'
        self.feed = Feed()
        self.control = Admission(self.feed, clock=lambda: self.feed.now)
        self.calls = []

    def flow(self, name, *, remote=True, run=None, **options):
        job = Action(run or (lambda ctx: Result({'ok': True})), remote)
        p = Flow(self.db, name, 'b'*40, 'a'*40, {'task': job}, window=self.window, **options)
        p.add([Spec('job'+str(n),'task') for n in range(ADAPTIVE_MAX + 3)])
        return p

    def claim(self, *pools, step=3, control=None):
        self.feed.now += step
        claims = claim_group(pools, ADAPTIVE_MAX, admission=control or self.control)
        self.calls.extend(claims)
        return len(claims)

    def test_rise_requires_sustained_headroom_and_full_baseline(self):
        p = self.flow('growing')
        self.assertEqual(self.claim(p), LIMIT)
        self.assertEqual(self.claim(p), 0)
        for _ in range(10):
            self.assertEqual(self.claim(p, step=0), 0)
        self.assertEqual(self.claim(p), min(4, ADAPTIVE_MAX - LIMIT))
        for _ in range(20):
            self.claim(p)
        self.assertEqual(len(self.calls), ADAPTIVE_MAX)
        self.assertEqual(p.claim_many(1), [])
        with p.transaction() as c:
            self.assertEqual(current(c, 10**12), LIMIT)
            self.assertEqual(c.execute('SELECT count(*) FROM flow_remote').fetchone()[0], ADAPTIVE_MAX)
        self.assertEqual(self.control.summary()['peak_target'], ADAPTIVE_MAX)

    def test_pressure_drains_without_revoking_or_claiming(self):
        for low in [(0.96, 4 << 30), (0.3, 700 << 20), None]:
            with self.subTest(sample=low):
                self.feed.value = (0.3, 4 << 30)
                p = self.flow('drain'+str(self.feed.now))
                for _ in range(3):
                    self.claim(p)
                self.assertGreater(len(self.calls), LIMIT)
                self.feed.value = low
                self.assertEqual(self.claim(p), 0)
                self.assertEqual(self.control.summary()['target'], LIMIT)
                with p.transaction() as c:
                    self.assertEqual(c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0], len(self.calls))
                while len(self.calls) >= LIMIT:
                    pool, job = self.calls.pop()
                    pool._execute(job)
                self.assertEqual(self.claim(p), 1)
                for pool, job in self.calls:
                    pool._execute(job)
                self.calls.clear()

    def test_explicit_pool_limit_and_local_worker_limit_do_not_expand(self):
        for name, options in [('explicit', {'parallel': LIMIT}), ('local', {'remote': False})]:
            p = self.flow(name, **options)
            claims = []
            for _ in range(5):
                claims.append(self.claim(p))
            self.assertEqual(claims, [LIMIT, 0, 0, 0, 0])
            for pool, job in self.calls:
                pool._execute(job)
            self.calls.clear()

    def test_provider_recovery_cannot_be_bypassed(self):
        p = self.flow('rate')
        for _ in range(3):
            self.claim(p)
        self.assertGreater(len(self.calls), LIMIT)
        epoch = self.window.enter(100)
        until = self.window.limited(epoch, 100, None)
        with patch('graph.time.time', return_value=until - 1):
            self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.summary()['target'], LIMIT)
        # The recovery probe still waits for global capacity to drain.
        with patch('graph.time.time', return_value=until + 1):
            self.assertEqual(self.claim(p), 0)
        self.window.success(self.window.enter(until + 1), until + 1)
        with patch('graph.time.time', return_value=until + 3):
            self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.summary()['target'], LIMIT)

    def test_active_foregrounds_share_one_capacity_and_pressure_wins(self):
        first, second = self.flow('first'), self.flow('second')
        other = Admission(self.feed, clock=lambda: self.feed.now)
        self.assertEqual(self.claim(first), LIMIT)
        self.assertEqual(self.claim(second, control=other), 0)
        for _ in range(4):
            self.feed.now += 3
            with ThreadPoolExecutor(2) as pool:
                futures = [pool.submit(claim_group, [p], ADAPTIVE_MAX, admission=a)
                           for p,a in ((first,self.control),(second,other))]
                for future in futures:
                    self.calls.extend(future.result())
            with first.transaction() as c:
                self.assertLessEqual(len(self.calls), current(c, time.time()))
        self.assertGreater(len(self.calls), LIMIT)
        other.sampler = Feed()
        other.sampler.value = (1,0)
        self.assertEqual(self.claim(second, control=other), 0)
        self.assertEqual(self.claim(first), 0)
        with first.transaction() as c:
            self.assertEqual(current(c, time.time()), LIMIT)
        other.close(second)
        self.control.close(first)
        with first.transaction() as c:
            self.assertEqual(c.execute('SELECT count(*) FROM flow_capacity').fetchone()[0], 0)

    def test_model_allowance_is_scoped_to_the_admitted_callback(self):
        entered = threading.Event()
        slots = []
        def model(ctx):
            with capacity.worker_slot() as n:
                slots.append(n)
                entered.set()
            return Result({'ok':True})
        p = self.flow('real_slots', run=model)
        for _ in range(3):
            self.claim(p)
        self.assertGreater(len(self.calls), LIMIT)
        flow, task = self.calls[-1]
        with patch.object(capacity,'ROOT',self.home), ThreadPoolExecutor(1) as pool:
            with ExitStack() as held:
                self.assertEqual([held.enter_context(capacity.worker_slot()) for _ in range(LIMIT)], list(range(LIMIT)))
                future = pool.submit(flow._execute,task)
                self.assertTrue(entered.wait(3))
            future.result()
            self.assertEqual(slots, [LIMIT])
            self.assertEqual(pool.submit(capacity._allowance.get).result(), LIMIT)
        for bad in (False, LIMIT-1, ADAPTIVE_MAX+1, float(LIMIT)):
            with self.assertRaises(ValueError), capacity.model_allowance(bad):
                self.fail('out-of-budget allowance was accepted')

    def test_external_high_slot_counts_after_shrink_even_with_a_low_hole(self):
        # Child process owns an extra slot acquired before the cap dropped.
        script = """import fcntl,sys
with open(sys.argv[1],'a') as f:
    fcntl.flock(f,fcntl.LOCK_EX)
    print('ready',flush=True)
    sys.stdin.readline()
"""
        with patch.object(capacity,'ROOT',self.home), ExitStack() as held:
            directory = self.home/'iteration'/'locks'
            for _ in range(LIMIT-1):
                held.enter_context(capacity.worker_slot())
            with subprocess.Popen([sys.executable, '-IB', '-c', script, str(directory/f'{LIMIT}.slot')],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as child:
                try:
                    self.assertEqual(child.stdout.readline(), 'ready\n')
                    self.assertIsNone(capacity._claim_slot(directory,LIMIT))
                    with capacity.model_allowance(LIMIT+1), capacity.worker_slot() as n:
                        self.assertEqual(n,LIMIT-1)
                finally:
                    child.stdin.close()
                    child.wait(timeout=3)
            with capacity.worker_slot() as n:
                self.assertEqual(n,LIMIT-1)

    def test_small_margin_caps_step_and_provider_epoch_cancels_early(self):
        p = self.flow('small')
        self.feed.value = (0.4,(1024 + 110) << 20)
        for _ in range(3):
            self.claim(p)
        self.assertEqual(len(self.calls),LIMIT+1)
        self.window.limited(self.window.enter(time.time()),time.time(),None)
        self.assertEqual(self.claim(p,step=0),0)
        self.assertEqual(self.control.summary()['target'],LIMIT)

    def test_aged_sample_and_unavailable_pressure_do_not_expand(self):
        p = self.flow('pause')
        self.claim(p)
        self.claim(p)
        self.assertEqual(self.claim(p,step=60),0)
        for cpu in [float('nan'), -1, float('inf')]:
            self.feed.value = (cpu,3<<30)
            self.assertEqual(self.claim(p),0)
        self.assertEqual(len(self.calls),LIMIT)

    def test_executor_cleanup_on_exception(self):
        p = self.flow('cleanup')
        fleet = Fleet([p])
        fleet.admission = self.control
        self.claim(p)
        with patch.object(fleet,'_serve',side_effect=RuntimeError('fixture')), self.assertRaises(RuntimeError):
            fleet.run()
        with p.transaction() as c:
            self.assertEqual(c.execute("SELECT count(*) FROM flow_capacity").fetchone()[0],0)

    def test_full_executor_reports_pressure_and_never_reserves_an_extra_job(self):
        p = self.flow('full')
        for _ in range(18):
            self.claim(p)
        self.assertEqual(len(self.calls), ADAPTIVE_MAX)
        self.feed.value = (1, 0)
        for _ in range(5):
            self.feed.now += 3
            self.assertEqual(claim_group([p],0,admission=self.control),[])
        self.assertEqual(self.control.summary()['target'], LIMIT)
        self.assertGreaterEqual(self.control.summary()['reasons']['pressure'],5)
        with p.transaction() as c:
            self.assertEqual(c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0],ADAPTIVE_MAX)
        # Even when a physical executor is full and SQLite has spare capacity,
        # a clock refresh is not an offer, lease or attempt.
        fresh = self.flow('disjoint')
        for pool, job in self.calls:
            pool._execute(job)
        self.feed.now += 3
        self.assertEqual(claim_group([fresh],0,admission=self.control),[])
        with p.transaction() as c:
            self.assertEqual(c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0],0)

    def test_a_pause_restarts_a_previously_expanded_vote_from_baseline(self):
        p = self.flow('old')
        for _ in range(3):
            self.claim(p)
        self.assertGreater(len(self.calls),LIMIT)
        self.assertEqual(self.claim(p,step=20),0)
        self.assertEqual(self.control.summary()['target'],LIMIT)
        self.assertEqual(self.claim(p),0)
        self.assertEqual(self.control.summary()['target'],LIMIT)
        self.claim(p)
        self.assertGreater(self.control.summary()['target'],LIMIT)

    def test_reentry_requires_new_samples_and_no_extra_pending_work_keeps_baseline(self):
        p = self.flow('restart')
        for _ in range(3):
            self.claim(p)
        self.assertGreater(len(self.calls),LIMIT)
        self.control.close(p)
        self.assertEqual(self.claim(p,step=60),0)
        self.assertEqual(self.control.summary()['target'],LIMIT)
        self.assertEqual(self.claim(p),0)
        self.assertEqual(self.control.summary()['target'],LIMIT)
        self.claim(p)
        self.assertGreater(self.control.summary()['target'],LIMIT)
        self.assertEqual(self.control.summary()['samples'],6)

    def test_no_extra_vote_for_a_queue_with_no_ready_followups(self):
        p = Flow(self.db,'exact','b'*40,'a'*40,{'task':Action(lambda _:Result({}),True)},window=self.window)
        p.add([Spec('n'+str(i),'task') for i in range(LIMIT)])
        for _ in range(6):
            self.claim(p)
        self.assertEqual(self.control.summary()['peak_target'],LIMIT)

    def test_failure_on_first_transaction_keeps_the_original_error(self):
        p = self.flow('bad')
        fleet = Fleet([p])
        fleet.admission = self.control
        with patch.object(p,'_graph',side_effect=RuntimeError('original')):
            with self.assertRaisesRegex(RuntimeError,'original'):
                fleet.run()

    def test_explicit_and_legacy_budgets_stay_fixed_when_reopened(self):
        p = self.flow('original',parallel=LIMIT)
        self.assertFalse(p.elastic)
        old = self.flow('original')
        self.assertFalse(old.elastic)
        new = self.flow('elastic')
        self.assertTrue(new.elastic)
        with self.assertRaisesRegex(ValueError,'budget'):
            self.flow('elastic',parallel=LIMIT)
        with self.assertRaisesRegex(ValueError,'budget'):
            self.flow('original',parallel=1)

    def test_fixed_foreground_does_not_consume_the_extension_with_its_offers(self):
        extra = self.flow('extra')
        other = Flow(self.db,'fixed','b'*40,'a'*40,{'local':Action(lambda _: Result({}))},window=self.window)
        other.add([Spec('n'+str(i),'local',risk=5) for i in range(6)])
        self.claim(extra)
        self.assertFalse(other.claim_many(6))
        self.claim(extra)
        self.assertFalse(other.claim_many(6))
        self.assertEqual(self.claim(extra),4)

    def test_local_prerequisite_retains_one_turn_while_models_are_above_base(self):
        from station import Registry, Plan
        from graph import LIMIT as base
        reg = Registry(self.db)
        for name, after in [('measure',()), ('check',('measure',))]:
            reg.put(Plan(name,'b'*40,base='a'*40,after=after))
        busy = self.flow('backlog')
        for _ in range(3):
            self.claim(busy)
        self.assertEqual(len(self.calls),base+4)
        local = Flow(self.db,'measure','b'*40,'a'*40,{
            'measure':Action(lambda _:Result({'verdict':'passed'})),
            'aggregate':Action(lambda _:Result({'failed':[],'skipped':[]}))},window=self.window)
        local.add([Spec('one','measure'), Spec('two','measure'), Spec('close','aggregate',after=('one','two'))])
        with local.transaction() as c:
            c.execute("UPDATE flow_node SET created=created-45 WHERE run='measure'")
        pool, job = self.calls.pop()
        pool._execute(job)
        self.assertEqual(self.claim(busy,local,step=0),1)
        self.assertIs(self.calls[-1][0],local)
        pool, job = self.calls.pop(0)
        pool._execute(job)
        self.assertEqual(self.claim(busy,local,step=0),1)
        self.assertIs(self.calls[-1][0],busy)
