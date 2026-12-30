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
from capacity import LIMIT, ProviderWindow

JOBS = 72


class Feed:
    def __init__(self):
        self.value = (0.4, 4 << 30)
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
        p.add([Spec('job'+str(n),'task') for n in range(JOBS)])
        return p

    def claim(self, *pools, step=3, control=None):
        self.feed.now += step
        claims = claim_group(pools, JOBS, admission=control or self.control)
        self.calls.extend(claims)
        return len(claims)

    def test_rise_requires_sustained_headroom_and_full_baseline(self):
        p = self.flow('growing')
        self.assertEqual(self.claim(p), LIMIT)
        self.assertEqual(self.claim(p), 0)
        for _ in range(10):
            self.assertEqual(self.claim(p, step=0), 0)
        self.assertEqual(self.claim(p), LIMIT // 4)
        for _ in range(20):
            self.claim(p)
        self.assertEqual(len(self.calls), JOBS)
        self.assertEqual(p.claim_many(1), [])
        with p.transaction() as c:
            self.assertEqual(current(c, 10**12), LIMIT)
            self.assertEqual(c.execute('SELECT count(*) FROM flow_remote').fetchone()[0], JOBS)
        self.assertGreaterEqual(self.control.summary()['peak_target'], JOBS)

    def test_small_cgroups_can_start_with_a_proportional_reserve(self):
        self.feed.memory_limit = 768 << 20
        self.feed.available = 512 << 20
        self.assertEqual(self.claim(self.flow('small_limit')), 3)

    def test_small_budget_on_first_interval_then_recovery_and_pressure(self):
        p = self.flow('scarce')
        self.feed.available = (1024 + 2 * 96) << 20
        self.assertEqual(self.claim(p), 2)
        self.assertEqual(p.claim_many(1), [])
        self.feed.process_room = 3
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.claim(p), 3)
        self.feed.value = (1.0, 3 << 30)
        self.assertEqual(self.claim(p), 0)
        self.assertLess(self.control.applied, 5)
        self.assertEqual(len(self.calls), 5)
        self.feed.value = (1., 0)
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, 0)
        for pool, job in self.calls:
            pool._execute(job)
        self.calls.clear()
        self.assertFalse(p.claim_many(1))
        self.feed.value = (0.4, 5 << 30)
        self.assertEqual(self.claim(p), 1)
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.claim(p), 3)

    def test_manual_max_survives_plentiful_resources(self):
        with patch.object(capacity, 'ADAPTIVE_MAX', LIMIT + 2):
            control = Admission(self.feed, clock=lambda: self.feed.now)
            p = self.flow('manual')
            for _ in range(12):
                self.claim(p, control=control)
            self.assertEqual(len(self.calls), LIMIT + 2)
            self.assertEqual(control.applied, LIMIT + 2)
            with self.assertRaises(ValueError), capacity.model_allowance(LIMIT + 3):
                self.fail('manually disabled slot')

    def test_sparse_locks_above_previously_supported_width_still_count(self):
        with patch.object(capacity, 'ROOT', self.home):
            d = self.home/'iteration'/'locks'
            d.mkdir(parents=True)
            with (d/'173.slot').open('a') as high:
                capacity.fcntl.flock(high, capacity.fcntl.LOCK_EX)
                self.assertIsNone(capacity._claim_slot(d, 1))
                with capacity.model_allowance(2), capacity.worker_slot() as k:
                    self.assertEqual(k, 0)
            with capacity.model_allowance(JOBS), ExitStack() as stack:
                ids = {stack.enter_context(capacity.worker_slot()) for _ in range(JOBS)}
                self.assertEqual(ids, set(range(JOBS)))

    def test_one_provider_probe_can_resume_after_zero_resource_budget(self):
        p = self.flow('probe')
        now = time.time()
        until = self.window.limited(self.window.enter(now), now, 5)
        self.feed.process_room = 0
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, 0)
        self.feed.process_room = 16
        self.feed.value = (.8, 3 << 30)
        with patch('graph.time.time', return_value=until - 1):
            self.assertEqual(self.claim(p), 0)
            self.assertEqual(self.control.applied, 1)
        with patch('graph.time.time', return_value=until + 1):
            self.assertEqual(self.claim(p), 1)
            self.assertEqual(self.claim(p), 0)
            with p.transaction() as c:
                self.assertEqual(c.execute("SELECT count(*) FROM flow_probe").fetchone()[0], 1)

    def test_local_ceiling_remains_visible_while_provider_recovers(self):
        p = self.flow('constrained', remote=False)
        self.feed.available = (1024 + 96) << 20
        with patch.object(self.window, 'status', return_value={'until':time.time()+60}):
            self.assertEqual(self.claim(p), 1)
            self.feed.value = (.1, 1024 << 20)
            self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, 1)
        self.assertEqual(self.control.vote[1], 'pressure_memory')

    def test_steady_build_load_allows_incremental_model_recovery(self):
        p = self.flow('compile')
        self.feed.process_room = 1
        self.assertEqual(self.claim(p), 1)
        self.feed.process_room = 30
        self.feed.value = (.772, 4 << 30)
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.claim(p), 1)
        self.assertEqual(self.control.applied, 2)
        self.assertEqual(self.claim(p), 0)
        self.feed.value = (.80, 4 << 30)
        self.assertEqual(self.claim(p), 0)
        self.feed.value = (.773, 4 << 30)
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.claim(p), 1)
        self.feed.process_room = 0
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, 0)

    def test_slow_recovery_never_expands_local_or_uncapped_hold_band(self):
        local = self.flow('work', remote=False)
        self.feed.process_room = 1
        self.assertEqual(self.claim(local), 1)
        self.feed.process_room = 30
        self.feed.value = (.75, 4 << 30)
        p = self.flow('more')
        for _ in range(3):
            self.assertEqual(self.claim(local, p), 0)
        self.assertEqual(self.control.applied, 1)
        self.feed.value = (.40, 4 << 30)
        self.assertEqual(self.claim(local, p), 0)
        self.assertEqual(self.claim(local, p), LIMIT - 1)
        self.feed.value = (.75, 4 << 30)
        for _ in range(3):
            self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, LIMIT)

    def test_peer_hold_does_not_copy_a_departing_low_vote(self):
        p = self.flow('low_peer')
        self.feed.process_room = 2
        self.assertEqual(self.claim(p), 2)
        other = Admission(Feed(), clock=lambda: self.feed.now)
        other.sampler.value = (.80, 4 << 30)
        for _ in range(3):
            self.assertEqual(self.claim(p, control=other), 0)
            self.assertEqual(other.applied, 2)
        self.control.close(p)
        self.assertEqual(self.claim(p, control=other), LIMIT - 2)
        self.assertEqual(len(self.calls), LIMIT)

    def test_peer_hold_remains_bounded_by_own_room(self):
        p = self.flow('low_room')
        self.feed.process_room = 2
        self.assertEqual(self.claim(p), 2)
        other = Admission(Feed(), clock=lambda: self.feed.now)
        other.sampler.value = (.80, 4 << 30)
        other.sampler.process_room = 3
        for _ in range(2):
            self.assertEqual(self.claim(p, control=other), 0)
        self.control.close(p)
        self.assertEqual(self.claim(p, control=other), 3)
        self.assertEqual(len(self.calls), 5)

    def test_small_vote_can_grow_again_while_a_peer_holds_baseline(self):
        p = self.flow('small_vote')
        peer = Admission(Feed(), clock=lambda: self.feed.now)
        self.assertEqual(self.claim(p), LIMIT)
        self.assertEqual(self.claim(p, control=peer), 0)
        self.feed.process_room = 1
        for _ in range(2):
            self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.target, LIMIT + 1)
        self.feed.process_room = 32
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.target, LIMIT + 1)
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, LIMIT)
        peer.close(p)
        self.assertEqual(self.claim(p, step=0), LIMIT // 4)

    def test_missing_peer_cannot_continue_zero_after_the_owner_exits(self):
        a, b = self.flow('owner'), self.flow('peer')
        other = Admission(Feed(), clock=lambda: self.feed.now)
        other.sampler.value = None
        self.feed.process_room = 0
        self.assertEqual(self.claim(a), 0)
        self.assertEqual(self.claim(b, control=other), 0)
        self.assertEqual(self.claim(b, control=other), 0)
        self.control.close(a)
        self.assertGreater(self.claim(b, control=other), 0)
        self.assertLessEqual(other.applied, LIMIT)

    def test_no_process_headroom_prevents_replacing_just_finished_work(self):
        p = self.flow('low_pids')
        self.claim(p)
        self.feed.process_room = 0
        self.assertEqual(self.claim(p), 0)
        pool, job = self.calls.pop()
        pool._execute(job)
        self.assertEqual(self.claim(p, step=0), 0)
        self.assertIsNone(p.claim())
        self.feed.process_room = 10
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, 1)
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.claim(p), 1)

    def test_recheck_the_lease_inside_the_slot_releasing_it_on_error(self):
        def stale():
            raise RuntimeError('expired')
        with patch.object(capacity, 'ROOT', self.home):
            with capacity.model_allowance(1, stale), self.assertRaisesRegex(RuntimeError, 'expired'):
                with capacity.worker_slot():
                    self.fail('expired model lease started')
            with capacity.worker_slot() as slot:
                self.assertEqual(slot, 0)

    def test_cpu_pressure_is_proportional_to_the_work_still_running(self):
        p = self.flow('compiling')
        peers = [self.control] + [Admission(self.feed, clock=lambda: self.feed.now) for _ in range(3)]
        for controller in peers:
            self.claim(p, control=controller, step=0)
        self.assertEqual(len(self.calls), LIMIT)
        self.feed.value = (1.0, 4 << 30)
        for turn in range(3):
            self.feed.now += 3
            for controller in peers:
                self.assertEqual(self.claim(p, control=controller, step=0), 0)
            with p.transaction() as c:
                self.assertEqual(current(c, time.time()), int(LIMIT * .8))
        while len(self.calls) > int(LIMIT * .8):
            pool, task = self.calls.pop()
            pool._execute(task)
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, int(len(self.calls) * .8))
        self.feed.process_room = 0
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.applied, 0)

    def test_underfilled_peers_do_not_multiply_the_same_cpu_cut(self):
        p = Flow(self.db, 'short', 'b'*40, 'a'*40, {'task': Action(lambda _: Result({}), True)},
                 window=self.window)
        p.add([Spec('n'+str(i), 'task') for i in range(4)])
        peers = [Admission(self.feed, clock=lambda: self.feed.now) for _ in range(4)]
        self.feed.value = (1.0, 4 << 30)
        expected = LIMIT
        for _ in range(3):
            for controller in peers:
                self.claim(p, control=controller, step=0)
                self.assertEqual(controller.applied, expected)
            self.feed.now += 3
            expected = int(expected * .8)

    def test_draining_peer_permits_growth_for_another_runnable_queue(self):
        tail = Flow(self.db, 'tail', 'b'*40, 'a'*40, {'task': Action(lambda _: Result({}), True)},
                    window=self.window)
        tail.add([Spec('last', 'task')])
        more = self.flow('more')
        other = Admission(self.feed, clock=lambda: self.feed.now)
        self.assertEqual(self.claim(tail), 1)
        self.assertEqual(self.claim(more, step=0, control=other), LIMIT - 1)
        for turn in range(3):
            self.assertEqual(self.claim(tail), 0)
            self.claim(more, step=0, control=other)
        self.assertGreater(len(self.calls), LIMIT)
        self.assertTrue(all(p is more for p, task in self.calls[LIMIT:]))

    def test_stale_or_busy_peer_head_cannot_authorize_growth(self):
        full = Flow(self.db, 'full', 'b'*40, 'a'*40, {'task': Action(lambda _: Result({}), True)},
                    window=self.window)
        full.add([Spec('n'+str(i), 'task') for i in range(LIMIT)])
        blocked = Flow(self.db, 'blocked', 'b'*40, 'a'*40,
                       {'task': Action(lambda _: Result({}), True, lambda _: ('editor',))}, window=self.window)
        blocked.add([Spec('edit', 'task')])
        other = Admission(self.feed, clock=lambda: self.feed.now)
        self.assertEqual(self.claim(full), LIMIT)
        self.assertEqual(self.claim(blocked, step=0, control=other), 0)
        with full.transaction() as c:
            key, = c.execute('SELECT id FROM flow_model_demand WHERE owner=?', (other.owner,)).fetchone()
            self.assertEqual(key, 'blocked:edit')
            c.execute('INSERT INTO writer VALUES(?,?)', ('editor', 'full:n0'))
        for _ in range(3):
            self.assertEqual(self.claim(full), 0)
        with full.transaction() as c:
            c.execute('DELETE FROM writer')
            c.execute('UPDATE flow_model_demand SET expires=0')
        for _ in range(3):
            self.assertEqual(self.claim(full), 0)
        self.assertEqual(self.claim(blocked, step=0, control=other), 0)
        blocked.pause()
        for _ in range(3):
            self.assertEqual(self.claim(full), 0)
        self.assertEqual(self.control.target, LIMIT)
        other.close(blocked)
        with full.transaction() as c:
            self.assertIsNone(c.execute('SELECT 1 FROM flow_model_demand').fetchone())

    def test_demand_follows_a_renewed_vote_but_not_a_future_one(self):
        from ready import open_queue
        def open_recursive(*args, **kwargs):
            connection = open_queue(*args, **kwargs)
            connection.execute('PRAGMA recursive_triggers=ON')
            return connection

        full = Flow(self.db, 'steady', 'b'*40, 'a'*40, {'task': Action(lambda _: Result({}), True)},
                    window=self.window)
        full.add([Spec('n'+str(i), 'task') for i in range(LIMIT)])
        other = Admission(self.feed, clock=lambda: self.feed.now)
        more = self.flow('waiting')
        self.assertEqual(self.claim(full), LIMIT)
        self.assertEqual(self.claim(more, step=0, control=other), 0)
        self.assertEqual(self.claim(full), 0)
        self.assertEqual(self.control.stable, 1)
        with patch('ready.open_queue', open_recursive):
            self.assertEqual(self.claim(more, step=0, control=other), 0)
        with full.transaction() as c:
            self.assertIsNotNone(c.execute('SELECT 1 FROM flow_model_demand WHERE owner=?',
                                           (other.owner,)).fetchone())
            # The offer can be short enough to survive a wall clock rollback
            # even though its owner's vote is from beyond the validity window.
            c.execute('UPDATE flow_capacity SET expires=? WHERE owner=?',
                      (time.time() + capacity.TTL + 30, other.owner))
        self.assertEqual(self.claim(full), 0)
        self.assertEqual(self.control.target, LIMIT)
        self.assertEqual(self.control.stable, 0)

    def test_summary_separates_capacity_wait_and_vote_lifetimes(self):
        p = self.flow('timed')
        self.assertEqual(self.claim(p), LIMIT)
        self.assertEqual(self.claim(p, step=1), 0)
        self.feed.value = (1.0, 4 << 30)
        self.assertEqual(self.claim(p, step=2), 0)
        self.feed.process_room = 0
        self.assertEqual(self.claim(p), 0)
        self.feed.process_room = 10
        self.feed.value = (.3, 0)
        self.assertEqual(self.claim(p), 0)
        self.feed.now += 30
        self.control.close(p)
        summary = self.control.summary()
        self.assertEqual(summary['reasons']['pressure'], 3)
        self.assertEqual(summary['vote_seconds'], {
            'missing': 3, 'pressure_cpu': 3, 'pressure_process': 3, 'pressure_memory': capacity.TTL,
        })
        # The first claim filled the budget with work still waiting. Later
        # observations expired between polls, even when the controller stalled.
        self.assertAlmostEqual(summary['wait_at_capacity_seconds'], 1 + 4 * 1.6)
        self.assertEqual(summary, self.control.summary())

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
                reduced = self.control.applied
                self.assertLessEqual(reduced, LIMIT)
                self.assertGreater(reduced, 0)
                with p.transaction() as c:
                    self.assertEqual(c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0], len(self.calls))
                while len(self.calls) >= reduced:
                    pool, job = self.calls.pop()
                    pool._execute(job)
                self.feed.value = (0.4, 3 << 30)
                self.assertEqual(self.claim(p), 1)
                for pool, job in self.calls:
                    pool._execute(job)
                self.calls.clear()
                self.control.close(p)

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
                futures = [pool.submit(claim_group, [p], JOBS, admission=a)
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
            self.assertEqual(current(c, time.time()), 0)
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
        for bad in (False, 0, -1, capacity.executor_size()+1, float(LIMIT)):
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

    def test_poll_expiring_before_claim_keeps_known_resource_limits(self):
        for index, (room, free, expected) in enumerate([
            (0, 4096, 0), (18, 0, 0), (2, 4096, 2), (18, 1120, 1), (48, 4096, LIMIT),
        ]):
            with self.subTest(room=room, free=free):
                self.db = self.home / f'delayed-{index}'
                p = self.flow('delayed')
                # Simulate contention between polling and the write transaction.
                clock = iter([0, capacity.TTL])
                control = Admission(self.feed, clock=lambda: next(clock))
                self.feed.process_room = room
                self.feed.available = free << 20
                self.assertEqual(self.claim(p, control=control), expected)
                self.assertEqual(control.applied, expected)
                self.assertEqual(p.claim_many(1), [])

    def test_delayed_local_pressure_survives_a_provider_pause(self):
        for room, free, vote in [(0, 4096, 'pressure_process'), (18, 0, 'pressure_memory')]:
            with self.subTest(vote=vote):
                self.db = self.home / vote
                p = self.flow('local', remote=False)
                clock = iter([0, capacity.TTL])
                control = Admission(self.feed, clock=lambda: next(clock))
                self.feed.process_room = room
                self.feed.available = free << 20
                with patch.object(self.window, 'status', return_value={'until':time.time()+30}):
                    self.assertEqual(self.claim(p, control=control), 0)
                with p.transaction() as c:
                    rows = c.execute('SELECT DISTINCT reason,vote,target FROM flow_admission')
                    self.assertEqual([tuple(row) for row in rows], [('capacity', vote, 0)])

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
        self.assertEqual(len(self.calls), JOBS)
        self.feed.value = (1, 0)
        for _ in range(5):
            self.feed.now += 3
            self.assertEqual(claim_group([p],0,admission=self.control),[])
        self.assertLess(self.control.applied, LIMIT)
        self.assertGreaterEqual(self.control.summary()['reasons']['pressure'],1)
        with p.transaction() as c:
            self.assertEqual(c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0],JOBS)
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

    def test_waiting_for_a_sibling_or_writer_does_not_trigger_growth(self):
        def resources(spec):
            return ('shared',) if spec.name in ('n0', 'writer') else ()
        action = Action(lambda _:Result({}), True, resources)
        p = Flow(self.db, 'dependencies', 'b'*40, 'a'*40, {'task':action}, window=self.window)
        p.add([Spec('n'+str(i),'task',risk=5) for i in range(LIMIT)] +
              [Spec('writer','task'), Spec('wait','task',after=('n0',))])
        self.assertEqual(self.claim(p), LIMIT)
        for _ in range(4):
            self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.control.summary()['peak_target'], LIMIT)
        p.add([Spec('independent','task')])
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.claim(p), 1)
        self.assertGreater(self.control.applied, LIMIT)

    def test_admission_separates_actual_claims_from_local_pressure_votes(self):
        p = self.flow('private-run')
        self.assertEqual(self.claim(p), LIMIT)
        self.feed.value = (1.0, 4 << 30)
        self.assertEqual(self.claim(p), 0)
        self.assertEqual(self.claim(p, step=0), 0)
        with p.transaction() as c:
            counts = [tuple(row) for row in c.execute(
                "SELECT reason,vote,count(*) FROM flow_admission GROUP BY reason,vote ORDER BY reason,vote")]
            self.assertEqual(counts, [('capacity', 'missing', JOBS-LIMIT),
                                      ('capacity', 'pressure_cpu', JOBS-LIMIT),
                                      ('claimed', 'missing', LIMIT)])
            self.assertEqual([tuple(r) for r in c.execute("SELECT DISTINCT active,models FROM flow_admission")],
                             [(LIMIT, LIMIT)])
            self.assertNotIn('private-run', str([tuple(r) for r in c.execute('SELECT * FROM flow_admission')]))

    def test_blocked_batch_and_cooldown_are_not_runnable_demand(self):
        p = Flow(self.db,'current','b'*40,'a'*40,{'task':Action(lambda _:Result({}),True)},window=self.window)
        p.add([Spec('n'+str(i),'task') for i in range(LIMIT)])
        self.assertEqual(self.claim(p), LIMIT)
        later = self.flow('later')
        cooling = self.flow('cooling')
        cooling.cooldown = time.time() + 120
        with p.transaction() as c:
            c.execute('INSERT INTO flow_edge(child,source) VALUES(?,?)', ('later','current'))
        for _ in range(4):
            self.assertEqual(self.claim(p, later, cooling), 0)
        self.assertEqual(self.control.summary()['peak_target'], LIMIT)
        cooling.cooldown = 0
        self.assertEqual(self.claim(p, later, cooling), 0)
        self.assertGreater(self.claim(p, later, cooling), 0)
        self.assertIs(self.calls[-1][0], cooling)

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
        self.assertEqual(self.claim(extra),LIMIT // 4)

    def test_aged_build_and_completed_field_do_not_wait_for_model_backlog(self):
        from graph import requirements
        busy = self.flow('backlog')
        for _ in range(3):
            self.claim(busy)
        peak = len(self.calls)
        self.assertGreater(peak, LIMIT)
        local = Flow(self.db, 'field', 'b'*40, 'a'*40, {
            'bundle': Action(lambda _: Result({})),
            'measure': Action(lambda _: Result({'verdict': 'passed'})),
            'aggregate': Action(lambda _: Result({'failed': [], 'skipped': []})),
        }, window=self.window, parallel=1)
        local.add([Spec('build', 'bundle'), Spec('one', 'measure', after=('build',)),
                   Spec('summary', 'aggregate', after=('one',))])
        with local.transaction() as c:
            c.execute("INSERT INTO flow_edge VALUES ('assess','field')")
            c.execute("UPDATE flow_node SET created=created-60 WHERE run='field' AND id!='field:summary'")
        # Preserve the total even at saturation. Two simultaneous completions
        # should leave one seat to this local chain and refill the other.
        self.assertFalse(self.claim(busy, local, step=0))
        for _ in range(2):
            pool, task = self.calls.pop()
            pool._execute(task)
        for stage in ('build', 'one', 'summary'):
            self.claim(busy, local, step=0)
            self.assertEqual(len(self.calls), peak)
            chain = [(p, t) for p, t in self.calls if p is local]
            self.assertEqual([t[0].key for _, t in chain], ['field:'+stage])
            with local.transaction() as c:
                self.assertEqual(requirements(c, 'assess'), {'field':'pending'})
            self.calls.remove(chain[0])
            local._execute(chain[0][1])
        with local.transaction() as c:
            self.assertFalse(requirements(c, 'assess'))

    def test_finishing_local_work_cannot_multiply_measured_model_room(self):
        from adaptive import PER_SLOT, RESERVE
        local = self.flow('local', remote=False, parallel=4)
        busy = self.flow('models')
        self.assertEqual(self.claim(local), 4)
        self.feed.value = (.4, RESERVE + PER_SLOT)
        self.assertEqual(self.claim(busy), 1)
        for _ in range(4):
            pool, task = self.calls.pop(0)
            pool._execute(task)
        self.assertFalse(self.claim(busy, step=0))
        self.assertFalse(busy.claim_many(4))
        self.assertEqual(self.claim(local, step=0), 4)
        self.feed.process_room = 1
        self.feed.value = (.4, 5 << 30)
        # At the next sample, process headroom replaces the memory bottleneck.
        self.assertFalse(self.claim(busy))
        for _ in range(4):
            pool, task = self.calls.pop()
            pool._execute(task)
        self.assertEqual(self.claim(busy, step=0), 1)
        self.assertFalse(busy.claim_many(4))
        self.control.close(busy)
        self.assertEqual(len(busy.claim_many(4)), 4)

    def test_add_model_vote_without_discarding_existing_limits(self):
        import sqlite3
        with sqlite3.connect(self.db) as c:
            c.execute('CREATE TABLE flow_capacity(owner TEXT PRIMARY KEY, target INTEGER, expires REAL)')
            c.execute('INSERT INTO flow_capacity VALUES (?,?,?)', ('older', 2, time.time()+10))
        pool = self.flow('upgrade')
        self.assertEqual(self.claim(pool), 2)
        with pool.transaction() as c:
            self.assertEqual(c.execute("SELECT target FROM flow_capacity WHERE owner='older'").fetchone()[0], 2)
            # The previous version writes a positional vote while we are still live.
            c.execute("INSERT OR REPLACE INTO flow_capacity VALUES (?,?,?)", ('older', 1, time.time()+10))
            self.assertEqual(current(c, time.time()), 1)
        self.control.close(pool)
        with pool.transaction() as c:
            self.assertFalse(c.execute("SELECT 1 FROM flow_model_limit").fetchone())

    def test_simple_pool_and_flow_share_the_same_model_budget(self):
        from ready import Job, Pool
        from adaptive import PER_SLOT, RESERVE
        local = self.flow('local', remote=False, parallel=4)
        models = self.flow('models')
        simple = Pool(self.db, [Job('model', 'test', lambda n: n, remote=True),
                                Job('local', 'test', lambda n: n)])
        self.assertEqual(self.claim(local), 4)
        self.feed.value = (.4, RESERVE + PER_SLOT)
        self.assertEqual(self.claim(models), 1)
        for _ in range(4):
            pool, task = self.calls.pop(0)
            pool._execute(task)
        light = simple.claim()
        self.assertEqual(light[0].key, 'local')
        self.assertIsNone(simple.claim())
        pool, task = self.calls.pop()
        pool._execute(task)
        job = simple.claim()
        self.assertEqual(job[0].key, 'model')
        self.assertFalse(self.claim(models, step=0))
        simple.finish(job, {})
        self.assertEqual(self.claim(models, step=0), 1)
        simple.finish(light, {})

    def test_local_prerequisite_retains_one_turn_while_models_are_above_base(self):
        from station import Registry, Plan
        from graph import LIMIT as base
        reg = Registry(self.db)
        for name, after in [('measure',()), ('check',('measure',))]:
            reg.put(Plan(name,'b'*40,base='a'*40,after=after))
        busy = self.flow('backlog')
        for _ in range(3):
            self.claim(busy)
        self.assertEqual(len(self.calls),base+base//4)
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
