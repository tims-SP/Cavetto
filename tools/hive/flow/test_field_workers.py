"""Local field width is pinned to the declaration, including across restarts."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

from cli import main
from field_suite import commands, node_result
from graph import LIMIT, Halt
from station import Registry, Plan, build


class FieldWorkers(TestCase):
    def test_node_receipts_require_tap_with_and_without_vm_modules(self):
        for case in ("web_file_drop", "web_startup"):
            with self.subTest(case=case):
                args = commands("node." + case)
                self.assertIn("--test-reporter=tap", args[:-1])
                self.assertEqual("--experimental-vm-modules" in args, case == "web_startup")
                self.assertEqual(args[-1], "tools/tests/test_" + case + ".mjs")
        tap = "# tests 2\n# pass 2\n# fail 0\n# skipped 0\n# cancelled 0\n# todo 0\n"
        self.assertEqual(node_result(tap, 0), dict(verdict="passed", tests=2, skips=0))
        self.assertEqual(node_result(tap, 1)["verdict"], "failed")
        self.assertEqual(node_result("ℹ tests 2\nℹ pass 2\n", 0)["verdict"], "failed")

    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.registry = Registry(Path(tmp.name) / 'queue.db')
        self.sha = 'a' * 40

    def test_default_record_does_not_invalidate_existing_queues(self):
        plan = Plan('old', self.sha)
        self.assertNotIn('workers', json.loads(plan.record()))
        self.assertIsNone(plan.workers)

    def test_round_trip_limits_and_restored_worker_count(self):
        requested = Plan('suite', self.sha, topics=('M1-CI',), workers=LIMIT)
        self.registry.put(requested)
        reopened = Registry(self.registry.db).load('suite')
        self.assertEqual(reopened.workers, LIMIT)
        with patch('station.scoped'), patch('station.exclusive'), patch('station.replayable', return_value=False), \
                patch('field_suite.Field') as factory:
            build(reopened)
            self.assertEqual(factory.call_args.kwargs['workers'], LIMIT)
        with self.assertRaises(Halt):
            self.registry.put(Plan('suite', self.sha, topics=('M1-CI',)))

    def test_invalid_option_cannot_create_work(self):
        for n in (0, -1, True, 1.0, LIMIT+1, '25'):
            with self.subTest(n=n), self.assertRaises(ValueError):
                Plan('wrong', self.sha, workers=n).record()
        with self.assertRaises(ValueError):
            Plan('fixed', self.sha, mode='focus', workers=1).record()
        with patch('cli.declare') as submit, self.assertRaises(Halt):
            main(['queue', 'a', '--contrast', '--workers', '2'])
        submit.assert_not_called()

    def test_cli_trades_no_scope_for_extra_workers(self):
        with patch('cli.declare') as submit, patch('cli.Registry'), patch('cli.display'):
            main(['queue', 'suite', '--revision', self.sha, '--topic', 'M1-CI',
                  '--workers', str(LIMIT), '--linux'])
            plan = submit.call_args.args[0]
            self.assertEqual((plan.workers, plan.topics, plan.linux), (LIMIT, ['M1-CI'], True))
