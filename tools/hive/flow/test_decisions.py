"""An abandoned preflight stays visible in history with its original scope."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

import cli
from decisions import inbox, preflight_reviews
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

    def test_major_view_only_escalates_current_choices_and_reviews(self):
        head = self.field.revision
        def group(name, stage, revision=head, **kw):
            return dict(name=name, revision=revision, stage=stage, nodes=kw.pop('nodes', []), **kw)
        choices = [dict(role='assign', topic='M1-SAVE', decision='fixture'),
                   dict(role='assign', topic='M1-RUNE-MOTION-RFC', decision='decision')]
        report = dict(revision=head, provider=dict(failures=1), expired=2, groups=[
            group('new', 'done', nodes=choices),
            group('old', 'done', revision='c'*40, nodes=choices),
            group('review', 'review', nodes=[dict(id='review:part', role='audit-part', decision='repair')]),
            group('handoff', 'done', outcome=dict(commit=head, pending=2)),
            group('unavailable', 'incomplete', outcome=dict(skipped=['ios_picker'])),
            group('red', 'failed', outcome=dict(failed=['node_stage_a'])),
            group('paused', 'paused'),
        ])
        with patch('cli.report', return_value=report), patch('cli.display') as show:
            self.assertEqual(cli.main(['decisions', '--major', '--json']), 0)
            rows = show.call_args.args[0]
            self.assertEqual({r['batch'] for r in rows}, {'new', 'review', 'handoff'})
            self.assertEqual(rows[0]['keys'], ['M1-RUNE-MOTION-RFC'])
            self.assertTrue(all(r['current'] for r in rows))
            self.assertEqual(cli.main(['decisions', '--json']), 0)
            all_rows = show.call_args.args[0]
            self.assertTrue({'platform', 'failed', 'retry', 'paused'} <= {r['stage'] for r in all_rows})
            self.assertIn('old', {r['batch'] for r in all_rows})
            with patch('sys.stderr'), self.assertRaises(SystemExit):
                cli.main(['decisions', '--major', '--history'])

    def test_preflights_merge_current_findings_and_never_relay_log_data(self):
        root = self.registry.db.parent
        rev, base, target = self.field.revision, self.field.base, 'd'*40
        data = dict(base=base, revision=rev, groups=[])
        def fixture(index, line, *, sha=rev, arch=target, rc=2):
            name = 'field-' + sha[:10] + '-' + format(index, '012x')
            data['groups'].append(dict(name=name, base=base, revision=sha))
            folder = root / 'plans' / (name + '-field')
            folder.mkdir(parents=True)
            (folder / 'work-sha').write_text(sha)
            body = dict.fromkeys(('direct','consumers','components','contracts','features','tasks'), [])
            (folder / 'plan').write_text(f'plan {arch} -> worktree 1s\n' + json.dumps(body))
            (folder / 'audit').write_text(
                f'工作树 {sha} 基线 {arch} 1s\n{line}\n本次检查退出码 {rc}\n')
            return folder
        fixture(1, 'review REVIEW-ASSERT private-test-path')
        fixture(2, 'review REVIEW-ASSERT private-test-path\nreview REVIEW-CONTRACT private-test-path')
        fixture(3, 'review REVIEW-ASSERT another-path')
        fixture(4, 'review REVIEW-ASSERT old', sha='e'*40)
        fixture(5, 'review REVIEW-ASSERT wrong-target', arch=base)
        fixture(6, 'review REVIEW-ASSERT incomplete', rc=3)
        interrupted = fixture(7, 'review REVIEW-ASSERT partial')
        (interrupted / 'audit').write_text('review REVIEW-ASSERT interrupted')
        with patch('field_suite.architecture_base', return_value=target) as select:
            row, = preflight_reviews(data, root)
            select.assert_called_once_with(rev, base)
        self.assertEqual((row['revision'], row['base']), (rev, target))
        self.assertEqual(row['keys'], ['REVIEW-ASSERT=2', 'REVIEW-CONTRACT=1'])
        self.assertNotIn('private-test-path', json.dumps(row))
