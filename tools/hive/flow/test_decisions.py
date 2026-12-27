"""An abandoned preflight stays visible in history with its original scope."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from decisions import inbox
from field_intake import make
from ledger import declared_revisions, snapshot
from station import Plan, Registry


class PendingDecisions(TestCase):
    def setUp(self):
        folder = self.enterContext(TemporaryDirectory())
        self.registry = Registry(Path(folder) / 'queue.db')
        self.field = Plan('field', 'b'*40, topics=('M1-CI',), base='a'*40)
        self.review = make('assess', self.field)
        for item in (self.field, self.review):
            self.registry.put(item)

    def pending(self, head):
        waiting = self.registry.blocked()
        with snapshot(self.registry.db) as c:
            declarations = declared_revisions(c, waiting)
        return inbox(dict(revision=head, groups=[], barriers=waiting, declarations=declarations))

    def test_unstarted_pair_is_historical_only_after_a_revision_change(self):
        current, = self.pending(self.field.revision)
        self.assertEqual(current['stage'], 'pending')
        self.assertTrue(current['current'])
        old, = self.pending('c'*40)
        self.assertEqual((old['stage'], old['revision']), ('history', self.field.revision))
        self.assertEqual(old['blocked'], [self.review.name])
        self.assertFalse(old['current'])
        self.assertEqual(self.registry.pending(), [self.field.name])

    def test_bad_or_absent_declaration_cannot_hide_a_wait(self):
        with self.registry.pool.transaction() as c:
            c.execute("UPDATE flow_plan SET stamp='changed' WHERE name=?", (self.review.name,))
        row, = self.pending('c'*40)
        self.assertEqual(row['stage'], 'pending')
        row, = inbox(dict(revision='c'*40, groups=[], barriers={'assess':{'field':'pending'}}))
        self.assertEqual(row['stage'], 'pending')

    def test_actual_failed_work_is_never_hidden_by_declarations(self):
        field = dict(name='field', revision='b'*40, stage='failed', nodes=[], outcome={})
        row, = inbox(dict(revision='c'*40, groups=[field], barriers={'assess':{'field':'incomplete'}},
                          declarations={'field':'b'*40, 'assess':'b'*40}))
        self.assertEqual(row['stage'], 'failed')
