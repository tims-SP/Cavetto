"""Revision-scoped counters from offline queue snapshots."""
from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import cli
from capacity import ProviderPaused, ProviderWindow
from graph import Action, Flow, Halt, Result, Spec
import throughput

REV = 'a' * 40
OTHER = 'b' * 40
PRIVATE = 'private-reply-or-token'


class ThroughputTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.db = Path(temp.name) / 'queue.db'
        self.window = ProviderWindow(temp.name)
        self.enterContext(patch.object(cli, 'DB', self.db))
        self.clock = self.enterContext(patch('ready.time.time', return_value=100))

    def group(self, name, *roles, revision=REV):
        actions = {r: Action(lambda _: Result({}), remote=r in ('develop', 'review')) for r in roles}
        flow = Flow(self.db, name, revision, OTHER, actions, lease=10, window=self.window)
        flow.add([Spec('n'+str(i), role) for i, role in enumerate(roles)])
        return flow

    def run_cli(self, *args):
        output = StringIO()
        with redirect_stdout(output):
            self.assertEqual(cli.main(['throughput', *args]), 0)
        self.assertNotIn(PRIVATE, output.getvalue())
        return output.getvalue()

    def read(self):
        return json.loads(self.run_cli('--revision', REV, '--json'))

    def test_no_database_no_creation_and_no_git_expressions(self):
        with patch.object(throughput, 'git', return_value=REV) as git:
            data = json.loads(self.run_cli('--json'))
            git.assert_called_once_with(throughput.N, 'rev-parse', 'HEAD')
            self.assertEqual((data['revision'], data['queue']), (REV, 'missing'))
            self.assertIsNone(data['regression']['scenarios_per_minute'])
            for value in ('', 'HEAD', 'HEAD~1', REV[:8], REV+'^{tree}', REV+'\n', 'g'*40):
                with self.subTest(value=value), self.assertRaises(Halt):
                    cli.main(['throughput', '--revision', value])
            self.assertEqual(git.call_count, 1)
        self.assertFalse(self.db.exists())

    def test_empty_run_and_foreign_leases_are_not_a_sample(self):
        self.group('empty')
        self.group('other', 'develop', revision=OTHER).claim()
        data = self.read()
        self.assertEqual((data['groups'], data['nodes'], data['leases']['peak']), (0, 0, 0))
        self.assertEqual(data['leases']['active'], 0)
        self.assertIsNone(data['events']['seconds'])
        self.assertIn('暂无', self.run_cli('--revision', REV))

    def test_replay_counts_concurrent_groups_only_for_one_revision(self):
        a = self.group('one', 'develop', 'measure')
        review = self.group('two', 'review')
        other = self.group('secret', 'unknown', revision=OTHER)
        first, second = a.claim_many(2)
        other.claim()
        self.clock.return_value = 105
        review.claim()
        a.pause()
        data = self.read()
        self.assertEqual(data['leases']['active_by_role'],
                         dict(development=1, verification=1, review=1, other=0))
        self.assertEqual((data['leases']['peak'], data['leases']['active']), (3, 3))
        self.clock.return_value = 110
        before = self.db.read_bytes()
        data = self.read()
        self.assertEqual(data['counts'], dict(expired=2, running=1))
        self.assertEqual((data['leases']['active'], data['leases']['expired']), (1, 2))
        self.assertEqual(self.db.read_bytes(), before)
        self.assertNotIn(first[-1], json.dumps(data))
        self.assertNotIn(second[-1], json.dumps(data))

    def field(self):
        flow = self.group('checks', 'measure', 'measure', 'measure', 'aggregate')
        answers = []
        for key, verdict in zip(('a', 'b', 'c'), ('passed', 'skipped', 'failed')):
            answers.append(dict(case=key, platform='local', verdict=verdict, tests=3,
                                skips=int(key=='b'), exit=int(key=='c'), raw=PRIVATE))
        answers.append(dict(counts=dict(passed=1, skipped=1, failed=1), verifications=5,
                            skipped=['b'], failed=['c'], recovered=0))
        for value in answers:
            flow.finish(flow.claim(), Result(value))
        return flow

    def test_instant_or_incomplete_samples_do_not_extrapolate(self):
        self.field()
        data = self.read()
        self.assertEqual(data['events']['seconds'], 0)
        self.assertIsNone(data['regression']['scenarios_per_minute'])
        self.clock.return_value = 180
        self.group('next', 'measure', 'aggregate')
        data = self.read()
        self.assertEqual(data['counts'], dict(done=4, ready=2))
        self.assertEqual(data['regression']['scenarios'], 3)
        self.assertIsNone(data['regression']['scenarios_per_minute'])

    def test_one_retry_and_independent_opinions_are_not_more_tests(self):
        self.field()
        work = self.group(PRIVATE, 'develop', 'review', 'assess', 'refute', 'assign', 'challenge')
        claim = work.claim()
        work.finish(claim, {'reason': PRIVATE}, False)
        self.clock.return_value = 220
        for _ in range(6):
            work.finish(work.claim(), Result(dict(opinion=dict(decision='exercise', finding=PRIVATE))))
        self.clock.return_value = 300
        foreign = self.group('unrelated', 'review', revision=OTHER)
        foreign.finish(foreign.claim(), Result(dict(opinion=dict(decision='exercise'))))
        data = self.read()
        self.assertEqual((data['nodes'], data['attempts'], data['retries']), (10, 11, 1))
        self.assertEqual(data['events']['seconds'], 120)
        self.assertEqual(data['regression']['scenarios_per_minute'], 1.5)
        self.assertEqual(data['regression']['checks'], 5)
        self.assertEqual(data['regression']['counts'], dict(passed=1, skipped=1, failed=1))
        self.assertEqual((data['opinions']['total'], data['opinions']['independent']), (6, 3))
        self.assertIn('产品验收', self.run_cli('--revision', REV))

    def test_inconsistent_or_non_regression_summary_is_never_green(self):
        flow = self.field()
        control = self.group('control', 'aggregate')
        control.finish(control.claim(), Result(dict(counts=dict(passed=7), verifications=900)))
        with flow.transaction() as c:
            c.execute("UPDATE job SET result=? WHERE id='checks:n0'",
                      (json.dumps(dict(case='a', platform='local', tests=True, skips=0, exit=0,
                                       verdict='passed', raw=PRIVATE)),))
        data = self.read()
        self.assertEqual(data['regression']['scenarios'], 0)
        self.assertEqual(data['regression']['invalid_groups'], 1)
        self.assertIsNone(data['regression']['scenarios_per_minute'])

    def test_linux_replaces_only_the_corresponding_skip_and_never_counts_it_twice(self):
        actions = dict(measure=Action(None, children=('linux',)), linux=Action(None), aggregate=Action(None))
        group = Flow(self.db, 'retry', REV, OTHER, actions, window=self.window)
        group.add([Spec('source', 'measure'), Spec('summary', 'aggregate', after=('source',))])
        local = dict(case='a', path='test_a.py', task='A', platform='local', exit=0,
                     verdict='skipped', tests=4, skips=1)
        group.finish(group.claim(), Result(local, [Spec('supplement', 'linux')]))
        self.assertEqual(self.read()['regression']['scenarios'], 0)
        self.clock.return_value = 160
        remote = dict(local, verdict='passed', platform='linux', skips=0)
        group.finish(group.claim(), Result(remote))
        total = dict(counts=dict(passed=1), verifications=4, skipped=[], failed=[], recovered=1)
        group.finish(group.claim(), Result(total))
        data = self.read()['regression']
        self.assertEqual((data['scenarios'], data['checks'], data['scenarios_per_minute']), (1, 4, 1))
        for bad in (dict(remote, task='B'), dict(remote, path='private.py'), {}, 'broken'):
            with self.subTest(bad=bad):
                with group.transaction() as c:
                    c.execute("UPDATE job SET result=? WHERE role='linux'", (json.dumps(bad),))
                self.assertEqual(self.read()['regression']['invalid_groups'], 1)

    def test_released_unstarted_claim_does_not_consume_a_retry_or_create_two_opinions(self):
        flow = self.group('deferred', 'review')
        self.assertTrue(flow.defer(flow.claim(), ProviderPaused(100, shared=True)))
        claim = flow.claim()
        self.assertEqual(self.read()['opinions']['total'], 0)
        self.assertTrue(flow.finish(claim, Result(dict(opinion=dict(decision='exercise', finding=PRIVATE)))))
        data = self.read()
        self.assertEqual((data['attempts'], data['retries'], data['leases']['peak']), (1, 0, 1))
        self.assertEqual((data['opinions']['total'], data['opinions']['independent']), (1, 1))
        self.assertIsNone(data['regression']['scenarios_per_minute'])
