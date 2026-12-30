"""Recovery restores the exact missing checkout, not the tests or a foreign checkout."""
import os
import subprocess as sp
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch
from graph import Halt, identity
from station import Plan
from field_suite import select
import certify
import assessment_gate as gate
import field_suite


class Ownership(TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.src = self.root / 'project'
        self.src.mkdir()
        self.git('init', '-q')
        self.git('-c', 'user.name=Test', '-c', 'user.email=test@localhost',
                 'commit', '--allow-empty', '-qm', 'root')
        self.rev = self.git('rev-parse', 'HEAD')
        self.enterContext(patch.object(certify, 'N', self.src))

    def git(self, *args):
        return sp.check_output(['git', *args], cwd=self.src, text=True).strip()

    def test_architecture_comparison_is_pinned_to_a_fetched_ancestor(self):
        self.git('update-ref', 'refs/remotes/origin/target', self.rev)
        self.git('-c', 'user.name=Test', '-c', 'user.email=test@localhost',
                 'commit', '--allow-empty', '-qm', 'candidate')
        candidate = self.git('rev-parse', 'HEAD')
        with patch.object(field_suite, 'N', self.src), patch.dict(os.environ):
            key = 'CAVETTO_HIVE_ARCH_BASE'
            os.environ.pop(key, None)
            self.assertEqual(field_suite.architecture_base(candidate, 'a'*40), 'a'*40)
            for bad in ('', 'HEAD', candidate, self.rev[:8], 'b'*40):
                os.environ[key] = bad
                with self.subTest(bad=bad), self.assertRaises(Halt):
                    field_suite.architecture_base(candidate, 'a'*40)
            os.environ[key] = self.rev
            self.assertEqual(field_suite.architecture_base(candidate, 'a'*40), self.rev)
            self.git('update-ref', 'refs/remotes/origin/target', candidate)
            with self.assertRaises(Halt):
                field_suite.architecture_base(candidate, 'a'*40)
            os.environ[key] = candidate
            with self.assertRaises(Halt):
                field_suite.architecture_base(self.rev, 'a'*40)

    def test_only_clean_detached_tree_of_this_repository_can_reconnect(self):
        tree = self.root / 'case'
        self.git('worktree', 'add', '-q', '--detach', tree, self.rev)
        certify.check_tree(tree, self.rev)
        with self.assertRaises(Halt):
            certify.check_tree(tree, 'f'*40)
        (tree/'draft').write_text('mine')
        with self.assertRaises(Halt):
            certify.check_tree(tree, self.rev)
        (tree/'draft').unlink()
        self.git('-C', tree, 'switch', '-qc', 'owner')
        with self.assertRaises(Halt):
            certify.check_tree(tree, self.rev)

    def test_independent_repository_at_same_revision_is_left_untouched(self):
        foreign = self.root / 'another'
        tree = self.root / 'case'
        self.git('clone', '-q', str(self.src), str(foreign))
        self.git('-C', foreign, 'worktree', 'add', '-q', '--detach', tree, self.rev)
        with self.assertRaises(Halt):
            certify.check_tree(tree, self.rev)
        self.assertTrue((tree/'.git').is_file())


class RestoredField(TestCase):
    def setUp(self):
        self.enterContext(patch.dict(os.environ))
        os.environ.pop('CAVETTO_HIVE_ARCH_BASE', None)
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.state = Path(tmp.name).resolve()
        self.enterContext(patch.object(gate, 'I', self.state))
        self.plan = Plan('example', 'b'*40, topics=('M1-CI',))
        self.path = self.state / 'verified/example'
        self.folder = self.state / 'plans/example-field'
        self.folder.mkdir(parents=True)
        self.paths = [p for _,_,p in select(self.plan.topics).values()]
        self.expected = identity([self.plan.revision, self.paths, self.plan.base])
        self.fetch = self.enterContext(patch.object(gate, 'checkout', return_value=self.path))
        self.verify = self.enterContext(patch.object(certify, 'check_tree'))
        self.prep = self.enterContext(patch.object(gate, 'prepare_one'))

    def test_missing_checkout_and_missing_plan_get_only_setup(self):
        with patch.object(gate, 'complete', return_value=False):
            gate.restore_field(self.plan)
        self.fetch.assert_called_once_with(self.plan.name, self.plan.revision)
        self.prep.assert_called_once_with(self.plan, self.path, 'example-field', ['tools/build.mjs',*self.paths])
        self.assertEqual((self.folder/'ready').read_text(), self.expected)

    def test_existing_completed_field_can_resume_without_npm(self):
        self.path.mkdir(parents=True)
        (self.folder/'ready').write_text(self.expected)
        with patch.object(gate, 'complete', return_value=True):
            gate.restore_field(self.plan)
        self.fetch.assert_not_called()
        self.prep.assert_not_called()
        self.verify.assert_called_once_with(self.path, self.plan.revision)

    def test_changed_scope_refuses_before_checkout(self):
        (self.folder/'ready').write_text('other')
        with self.assertRaises(Halt):
            gate.restore_field(self.plan)
        self.fetch.assert_not_called()

    def test_different_architecture_target_cannot_reuse_ready_marker(self):
        (self.folder/'ready').write_text(self.expected)
        with patch.object(gate, 'architecture_base', return_value='a'*40), self.assertRaises(Halt):
            gate.restore_field(self.plan)
        self.fetch.assert_not_called()

    def test_failed_rebuild_cannot_publish_a_ready_marker(self):
        self.prep.side_effect = Halt('missing prerequisite')
        with self.assertRaises(Halt):
            gate.restore_field(self.plan)
        self.assertFalse((self.folder/'ready').exists())
