"""A cold queue has receipts but no generated checkout outputs."""
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch

from graph import Action, Flow, Halt, Result, Spec
from capacity import ProviderWindow
from delivery import proof
from field_recovery import recover_bundle
from station import Plan, build


class FieldRecovery(TestCase):
    targets = ('solid', 'settings-solid', 'staging-board', 'extra')

    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        for module in ('delivery', 'workshop'):
            self.enterContext(patch(module + '.I', root))
        self.plan = Plan('field', 'a' * 40, topics=('M3-SDK',))
        self.repo = root / 'checkout'
        self.logs = root / 'logs/field'
        self.logs.mkdir(parents=True)
        self.dist = self.repo / 'dist'
        self.dist.mkdir(parents=True)
        refs = []
        for profile, suffix in [('release', '.js'), ('debug', '.debug.js')]:
            log = self.logs / ('original-' + profile + '.log')
            log.write_text(''.join('  dist/' + n + suffix + '  10kb\n' for n in self.targets))
            refs.append(proof(log))
        self.first = self.logs / 'prior.log'
        self.first.write_text('passed')
        actions = {
            'bundle': Action(lambda ctx: Result(dict(source=ctx.revision, evidence=refs))),
            'measure': Action(lambda ctx: Result(dict(case=ctx.name, evidence=proof(self.first)))),
            'aggregate': Action(lambda ctx: Result({})),
        }
        self.pool = Flow(root / 'db', self.plan.name, self.plan.revision, self.plan.base,
                         actions, window=ProviderWindow(root))
        self.pool.add([Spec('build', 'bundle'), Spec('prior', 'measure', after=('build',), risk=5),
                       Spec('next', 'measure', after=('build',), risk=1),
                       Spec('summary', 'aggregate', after=('prior', 'next'))])
        self.pool._execute(self.pool.claim())
        self.pool._execute(self.pool.claim())
        self.assertEqual(self.pool.states()['next'], 'ready')
        self.field = SimpleNamespace(repo=self.repo, rev=self.plan.revision, pool=self.pool,
                                     folder=self.logs, files={'prior': ('SDK', 'script', 'a.ts'),
                                                             'next': ('SDK', 'node', 'b.mjs')},
                                     summary=None)
        self.check = self.enterContext(patch('field_recovery.check_tree'))
        self.run_build = self.enterContext(patch('field_recovery.sp.run', side_effect=self.generate))

    def generate(self, cmd, **kwargs):
        self.assertEqual(kwargs['cwd'], self.repo)
        self.assertTrue(kwargs['check'])
        self.assertIsNone(self.pool.claim(), 'a second dispatcher claimed work during recovery')
        debug = '--profile=debug' in cmd
        names = self.targets if cmd[2] == '--all' else [cmd[2].removeprefix('--target=')]
        for name in names:
            artifact = name + ('.debug.js' if debug else '.js')
            for part in ['', '.manifest.json'] + (['.map'] if debug else []):
                (self.dist / (artifact + part)).write_text('generated')

    def history(self):
        with self.pool.transaction() as c:
            return [tuple(r) for r in c.execute(
                'SELECT id,state,attempt,result,due FROM job JOIN flow_node USING(id) ORDER BY id')]

    def test_station_recovers_cold_checkout_once_and_preserves_finished_work(self):
        before = self.history()
        with patch('station.scoped'), patch('station.exclusive'), patch('station.replayable', return_value=False), \
                patch('field_suite.Field', return_value=self.field):
            build(self.plan)
            build(self.plan)
        self.assertEqual(self.run_build.call_count, 2)
        self.assertEqual(len(list(self.logs.glob('restore-*.log'))), 1)
        self.assertEqual(self.history(), before)
        self.assertEqual(self.pool.claim()[0].key, 'field:next')

    def test_only_rebuild_the_missing_target_and_profile(self):
        recover_bundle(self.field)
        self.run_build.reset_mock()
        (self.dist / 'extra.debug.js.map').unlink()
        recover_bundle(self.field)
        self.run_build.assert_called_once()
        self.assertEqual(self.run_build.call_args.args[0][2:], ['--target=extra', '--profile=debug'])

    def test_active_worker_prevents_writes(self):
        self.pool.claim()
        # A pending sibling still needs the bundle.
        self.pool.add([Spec('sibling', 'measure', after=('build',))])
        self.field.files['sibling'] = ('SDK', 'script', 'c.ts')
        before = self.history()
        with self.assertRaises(Halt):
            recover_bundle(self.field)
        self.assertEqual(self.history(), before)
        self.run_build.assert_not_called()

    def test_changed_finished_case_or_bundle_log_blocks_recovery(self):
        for path in [self.first, self.logs / 'original-release.log', self.logs / 'original-debug.log']:
            old = path.read_text()
            path.write_text('changed')
            with self.assertRaises(Halt):
                recover_bundle(self.field)
            path.write_text(old)
        self.run_build.assert_not_called()

    def test_incomplete_or_foreign_build_receipt_cannot_authorize_recovery(self):
        with self.pool.transaction() as c:
            original = c.execute("SELECT result FROM job WHERE role='bundle'").fetchone()[0]
        for sql in ["json_set(?,'$.source','other')", "json_remove(?,'$.evidence[1]')"]:
            with self.pool.transaction() as c:
                c.execute('UPDATE job SET result=' + sql + " WHERE role='bundle'", (original,))
            with self.assertRaises(Halt):
                recover_bundle(self.field)
        self.run_build.assert_not_called()

    def test_missing_bundle_does_not_permit_writing_a_linked_manifest(self):
        (self.dist / 'solid.js.manifest.json').symlink_to(self.first)
        with self.assertRaises(Halt):
            recover_bundle(self.field)
        self.run_build.assert_not_called()

    def test_successful_command_with_incomplete_outputs_is_rejected(self):
        self.run_build.side_effect = None
        before = self.history()
        with self.assertRaises(Halt):
            recover_bundle(self.field)
        self.assertEqual(self.history(), before)

    def test_source_change_and_build_failure_release_the_dispatch_gate(self):
        before = self.history()
        self.check.side_effect = Halt('dirty tree')
        with self.assertRaises(Halt):
            recover_bundle(self.field)
        self.run_build.assert_not_called()
        self.check.side_effect = None
        self.run_build.side_effect = OSError('build failed')
        with self.assertRaises(OSError):
            recover_bundle(self.field)
        self.assertEqual(self.history(), before)
        self.assertEqual(self.pool.claim()[0].key, 'field:next')

    def test_no_remaining_bundle_consumers(self):
        self.pool._execute(self.pool.claim())
        recover_bundle(self.field)
        self.run_build.assert_not_called()

    def test_pause_while_rebuilding_is_preserved(self):
        def pause_then_generate(*args, **kwargs):
            if self.run_build.call_count == 1:
                self.pool.pause()
            self.generate(*args, **kwargs)
        self.run_build.side_effect = pause_then_generate
        recover_bundle(self.field)
        self.assertIsNone(self.pool.claim())
        self.pool.resume()
        self.assertEqual(self.pool.claim()[0].key, 'field:next')
