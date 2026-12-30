"""Prove that generated repositories cannot be discovered by product scans."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tree_paths import checkout_root, ensure_root, has_workspace


class CheckoutPaths(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name).resolve()
        self.enterContext(patch.object(Path, 'home', return_value=self.home))
        self.repo = self.home / 'development' / 'Cavetto 示例'
        self.state = self.repo / 'tools/hive/iteration'
        self.state.mkdir(parents=True)

    def test_reopen_and_disjoint_repositories(self):
        tree = ensure_root(self.state)
        other = ensure_root(self.home / 'other/Cavetto 示例/tools/hive/iteration')
        self.assertNotEqual(tree, other)
        self.assertEqual(tree, checkout_root(self.state))
        self.assertFalse(tree.is_relative_to(self.repo))
        (tree / 'job').mkdir()
        (tree / 'job/Cargo.toml').write_text('[package]')
        self.assertFalse(list(self.repo.rglob('Cargo.toml')))
        self.assertTrue(has_workspace(self.state, 'job'))
        self.assertEqual(tree, ensure_root(self.state))

    def test_legacy_checkout_must_not_be_replaced(self):
        old = self.state / 'verified' / 'pending'
        old.mkdir(parents=True)
        (old / 'note').write_text('keep')
        self.assertTrue(has_workspace(self.state, 'pending'))
        with self.assertRaisesRegex(ValueError, 'worktree move'):
            ensure_root(self.state)
        self.assertEqual((old / 'note').read_text(), 'keep')
        self.assertFalse(checkout_root(self.state).exists())

    def test_external_alias_rejected_before_creation(self):
        (self.home / '.local').symlink_to(self.repo, target_is_directory=True)
        with self.assertRaises(ValueError):
            ensure_root(self.state)
        self.assertFalse((self.repo / 'share').exists())

    def test_existing_private_links_and_evidence_reserve_the_name(self):
        root = ensure_root(self.state)
        self.assertFalse(has_workspace(self.state, 'unused'))
        (root / 'broken').symlink_to(root / 'absent')
        (self.state / 'logs' / 'partial').mkdir(parents=True)
        self.assertTrue(has_workspace(self.state, 'broken'))
        self.assertTrue(has_workspace(self.state, 'partial'))

    def test_orphaned_preflight_outputs_reserve_only_their_batch(self):
        plans = self.state / 'plans'
        plans.mkdir()
        (plans / 'reader-master').mkdir()
        (plans / 'desktop-field').mkdir()
        (plans / 'images-worker').symlink_to(plans / 'removed')
        self.assertTrue(has_workspace(self.state, 'reader'))
        self.assertTrue(has_workspace(self.state, 'desktop'))
        self.assertTrue(has_workspace(self.state, 'images'))
        self.assertFalse(has_workspace(self.state, 'read'))
        self.assertFalse(has_workspace(self.state, 'reader-new'))

    def test_standalone_keeps_existing_layout(self):
        state = self.home / 'pool/iteration'
        self.assertEqual(ensure_root(state), state / 'verified')
