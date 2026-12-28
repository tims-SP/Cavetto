"""Foreground cutoffs use a temporary real queue and a controlled clock."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event
import time
import unittest
from unittest.mock import Mock, patch

from graph import Action, Fleet, Flow, Result, Spec, claim_group
from capacity import LIMIT, ProviderWindow
from ready import open_queue
from station import Plan, Registry, Station


class AdmissionDeadlineTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.db = Path(tmp.name) / 'jobs'
        self.registry = Registry(self.db)
        self.window = ProviderWindow(self.db.parent)
        self.calls = []
        self.plan = Plan('batch', 'b' * 40, base='a' * 40)
        self.registry.put(self.plan)
        self.now = time.time()
        self.end = self.now + 1
        self.enterContext(patch('time.time', lambda: self.now))

    def expire(self):
        self.now = self.end

    def work(self, ctx):
        self.calls.append((ctx.name, ctx.attempt))
        return Result({'ok': True})

    def flow(self, *specs, name='batch'):
        actions = {'check': Action(self.work, remote=True, resources=lambda s: ('file:' + s.name,)),
                   'local': Action(self.work)}
        pool = Flow(self.db, name, self.plan.revision, self.plan.base,
                    actions, window=self.window)
        pool.add(specs or [Spec('check', 'check', attempts=1)])
        return pool

    def assert_unstarted(self, pool, claims=0):
        self.assertEqual(self.calls, [])
        with pool.transaction() as c:
            self.assertEqual({tuple(r) for r in c.execute('SELECT state,attempt,token FROM job')},
                             {('ready', 0, None)})
            self.assertEqual(c.execute("SELECT count(*) FROM event WHERE state='running'").fetchone()[0],
                             claims)
            self.assertEqual(c.execute('SELECT count(*) FROM flow_lease_kind').fetchone()[0], claims)
            for table in ['writer', 'flow_deadline', 'flow_probe', 'flow_remote']:
                self.assertFalse(c.execute('SELECT * FROM ' + table).fetchall(), table)
            self.assertFalse(c.execute('SELECT * FROM flow_offer WHERE expires>?', (self.end,)).fetchall())

    def test_refresh_crossing_cutoff_never_claims(self):
        pool = self.flow()
        Fleet([pool]).run(until=self.end, refresh=lambda _: self.expire())
        self.assert_unstarted(pool)

    def test_waiting_for_sqlite_writer_does_not_extend_budget(self):
        pool = self.flow()
        waiting = Event()

        def observe(*args, **kwargs):
            db = open_queue(*args, **kwargs)
            db.set_trace_callback(lambda sql: waiting.set() if sql == 'BEGIN IMMEDIATE' else None)
            return db

        with ThreadPoolExecutor(max_workers=1) as executor, patch('ready.open_queue', observe):
            with self.registry.pool.transaction():
                waiting.clear()
                future = executor.submit(pool.run, until=self.end)
                self.assertTrue(waiting.wait(5))
                self.expire()
            self.assertEqual(future.result(timeout=5), {'check': 'ready'})
        self.assert_unstarted(pool)

    def test_extended_ranking_never_reserves(self):
        pool = self.flow()
        graph = pool._graph

        def inspect(db):
            rows = graph(db)
            self.expire()
            return rows

        with patch.object(pool, '_graph', inspect):
            pool.run(until=self.end)
        self.assert_unstarted(pool)

    def test_claimed_work_still_waiting_for_lease_check_returns_its_slot(self):
        self.window.limited(self.window.enter(self.now - 90), self.now - 90)
        pool = self.flow()
        current = pool.current

        def slow_lease_check(*args):
            valid = current(*args)
            self.expire()
            return valid

        with patch.object(pool, 'current', slow_lease_check):
            pool.run(until=self.end)
        self.assert_unstarted(pool, claims=1)
        self.assertEqual(self.flow().run(), {'check': 'done'})
        self.assertEqual(self.calls, [('check', 1)])

    def test_cutoff_during_binding_spares_remaining_claims(self):
        pool = self.flow(Spec('first', 'check'), Spec('next', 'check'))
        bind = pool._bind

        def slow_binding(*args, **kwargs):
            self.expire()
            return bind(*args, **kwargs)

        with patch.object(pool, '_bind', slow_binding):
            pool.run(until=self.end)
        self.assert_unstarted(pool)

    def test_priority_offer_does_not_outlive_controller(self):
        busy = self.flow(*(Spec('job' + str(n), 'check') for n in range(LIMIT)), name='busy')
        held = busy.claim_many(LIMIT)
        priority = self.flow(Spec('high', 'local', risk=5))
        self.assertEqual(claim_group([priority], 1, until=self.end), [])
        with busy.transaction() as c:
            self.assertEqual(c.execute("SELECT expires FROM flow_offer WHERE id='batch:high'").fetchone()[0],
                             self.end)
        self.expire()
        busy._execute(held[0])
        other = self.flow(Spec('low', 'check'), name='other')
        self.assertIsNotNone(other.claim())

    def test_in_progress_completes_and_resume_only_runs_successor(self):
        original = self.work

        def in_progress(ctx):
            self.expire()
            return original(ctx)

        self.work = in_progress
        specs = [Spec('first', 'check'), Spec('next', 'check', after=('first',))]
        pool = self.flow(*specs)
        self.assertEqual(pool.run(until=self.end), {'first': 'done', 'next': 'ready'})
        self.assertEqual(self.calls, [('first', 1)])
        self.assertEqual(self.flow(*specs).run(), {'first': 'done', 'next': 'done'})
        self.assertEqual(self.calls, [('first', 1), ('next', 1)])

    def test_discovery_crossing_cutoff_does_not_start_checkout(self):
        loaded = []
        pending = self.registry.pending

        def discover(**kwargs):
            self.expire()
            return pending(**kwargs)

        def load(plan):
            loaded.append(plan.name)
            return self.flow(), None

        with patch.object(self.registry, 'pending', discover):
            result = Station(self.registry, load).run(discover=True, seconds=1)
        self.assertTrue(result['timed_out'])
        self.assertFalse(result['finished'])
        self.assertFalse(loaded)
        self.assertEqual(self.registry.pending(), ['batch'])
        self.assertTrue(Station(self.registry, load).run(discover=True)['finished'])
        self.assertEqual(loaded, ['batch'])

    def test_slow_routing_decision_does_not_launch_new_work(self):
        router = Mock()
        router.stamp.side_effect = lambda *args: (self.expire(), 'stamp')
        loader = Mock()
        result = Station(self.registry, loader).run(['batch'], router=router, seconds=1)
        self.assertTrue(result['timed_out'])
        self.assertFalse(result['requested_finished'])
        router.run.assert_not_called()
        loader.assert_not_called()

    def finish_on_cutoff(self, *requested):
        self.registry.put(Plan('child', self.plan.revision, base=self.plan.base, after=('batch',)))
        original = self.work

        def in_progress(ctx):
            self.expire()
            return original(ctx)

        self.work = in_progress

        def load(plan):
            return self.flow(Spec(plan.name, 'check'), name=plan.name), None

        station = Station(self.registry, load)
        station.attach('batch')
        result = station.run(requested, discover=not requested, seconds=1)
        self.assertEqual(self.registry.pending(), ['child'])
        self.assertTrue(Station(self.registry, load).run(discover=True)['finished'])
        self.assertEqual(self.calls, [('batch', 1), ('child', 1)])
        return result

    def test_discovery_keeps_newly_unblocked_batch_pending_after_drain(self):
        result = self.finish_on_cutoff()
        self.assertTrue(result['timed_out'])
        self.assertFalse(result['finished'])

    def test_named_work_is_pending_when_its_last_dependency_finishes_at_cutoff(self):
        result = self.finish_on_cutoff('child')
        self.assertTrue(result['timed_out'])
        self.assertFalse(result['requested_finished'])

    def test_out_of_scope_followup_does_not_invalidate_completed_work(self):
        result = self.finish_on_cutoff('batch')
        self.assertFalse(result['timed_out'])
        self.assertTrue(result['requested_finished'])


if __name__ == '__main__':
    unittest.main()
