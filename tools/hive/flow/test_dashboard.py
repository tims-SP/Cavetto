"""Publishing live progress must leave the source snapshot clean during the write."""
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

import dashboard
import development
import workshop
from graph import Halt


class Publishing(TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        rules = Path(dashboard.__file__).resolve().parents[1]/'.gitignore'
        (self.root/'.gitignore').write_bytes(rules.read_bytes())
        self.git('init', '-q')
        self.git('add', '.gitignore')
        self.git('-c', 'user.name=Test', '-c', 'user.email=test@localhost',
                 'commit', '-qm', 'ignore generated reports')
        self.rev = self.git('rev-parse', 'HEAD')
        iteration = self.root/'iteration'
        (iteration/'locks').mkdir(parents=True)
        for module in (workshop, dashboard):
            self.enterContext(patch.object(module, 'I', iteration))
        self.enterContext(patch.object(development, 'N', self.root))
        self.enterContext(patch.object(dashboard, 'page', return_value='current'))
        self.out = self.root/'flow-board.html'
        self.out.write_text('previous')

    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.root, text=True).strip()

    def test_workers_checking_during_export_still_detect_source_changes(self):
        sync = os.fsync
        def check(fd):
            sync(fd)
            self.assertEqual(self.out.read_text(), 'previous')
            development.snapshot(self.rev)
            (self.root/'changed.py').write_text('# source')
            with self.assertRaises(Halt):
                development.snapshot(self.rev)

        with patch.object(dashboard.os, 'fsync', side_effect=check) as observed:
            self.assertEqual(dashboard.export({}), self.out)
            observed.assert_called_once()
        self.assertEqual(self.out.read_text(), 'current')

    def test_failed_sync_preserves_board_and_removes_temporary_file(self):
        with patch.object(dashboard.os, 'fsync', side_effect=OSError('disk full')):
            with self.assertRaisesRegex(OSError, 'disk full'):
                dashboard.export({})
        self.assertEqual(self.out.read_text(), 'previous')
        self.assertEqual(list(self.root.glob('.flow-view-*')), [])
