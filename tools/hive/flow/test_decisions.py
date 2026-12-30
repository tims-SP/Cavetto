"""An abandoned preflight stays visible in history with its original scope."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

import cli
import ledger
from capacity import ProviderWindow
from dashboard import public
from decisions import inbox, preflight_reviews
from field_intake import make
from graph import Action, Flow, Halt, Result, Spec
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

    def report(self, head, run=None):
        root = self.registry.db.parent
        with patch.multiple(ledger, I=root, BASE=self.field.base, WINDOW=ProviderWindow(root)), \
                patch.object(ledger, 'git', return_value=head):
            return ledger.report(self.registry.db, run, include_catalog=False)

    def measure(self, plan, verdict):
        summary = dict(counts={verdict: 1}, failed=['case'] if verdict == 'failed' else [], skipped=[])
        actions = {'measure': Action(lambda _: Result(dict(verdict=verdict, reason='private detail'))),
                   'aggregate': Action(lambda _: Result(summary))}
        field = Flow(self.registry.db, plan.name, plan.revision, plan.base, actions,
                     window=ProviderWindow(self.registry.db.parent))
        field.add([Spec('case', 'measure'), Spec('summary', 'aggregate', after=('case',))])
        field.run()

    def proposal(self):
        self.registry.put(Plan('draft', self.field.revision, 'proposals', topics=['M1-SAVE'],
                               observation=self.field.name, base=self.field.base, contract='d'*64))

    def test_preflight_only_implementation_is_visible_without_granting_progress(self):
        plan = Plan('create', self.field.revision, 'develop', topics=['M1-SAVE'],
                    base=self.field.base, contract='d'*64)
        self.registry.put(plan)
        self.measure(self.field, 'passed')
        before = self.registry.pending()
        scoped = self.report(plan.revision, plan.name)
        self.assertEqual(scoped['groups'], [])
        self.assertEqual(scoped['counts'], {})
        self.assertEqual(scoped['unstarted_development'],
                         {'create':dict(revision=plan.revision,topics=['M1-SAVE'])})
        row, = inbox(scoped)
        self.assertEqual((row['stage'],row['current'],row['keys']),('pending',True,['M1-SAVE']))
        self.assertFalse(self.report(plan.revision, self.field.name)['unstarted_development'])
        old, = public(dict(self.report('c'*40), catalog=[]))['inbox']
        self.assertEqual((old['stage'],old['current']),('history',False))
        self.assertEqual(self.registry.pending(), before)
        flow = Flow(self.registry.db, plan.name, plan.revision, plan.base,
                    {'develop': Action(lambda _: Result({}))}, window=ProviderWindow(self.registry.db.parent))
        self.assertTrue(self.report(plan.revision)['unstarted_development'])
        flow.add([Spec('save', 'develop')])
        self.assertFalse(self.report(plan.revision)['unstarted_development'])

    def test_unstarted_proposal_is_visible_without_creating_work_or_reporting_failure(self):
        self.measure(self.field, 'passed')
        self.proposal()
        before = self.registry.pending()
        current = self.report(self.field.revision)
        row, = inbox(current)
        self.assertEqual((row['batch'], row['stage'], row['current']), ('draft', 'pending', True))
        self.assertEqual(set(row['keys']), {'M1-SAVE', self.field.name})
        self.assertEqual([g['name'] for g in current['groups']], [self.field.name])
        self.assertEqual((current['active'], current['barriers']), (0, {}))
        self.assertFalse(inbox(self.report(self.field.revision, self.field.name)))
        with patch('cli.report', return_value=current), patch('cli.display') as show:
            cli.main(['decisions', '--major', '--json'])
            show.assert_called_once_with([])
        old = self.report('c'*40)
        historical, = public(dict(old, catalog=[]))['inbox']
        self.assertEqual((historical['stage'], historical['current']), ('history', False))
        with patch('cli.report', return_value=old), patch('cli.display') as show:
            cli.main(['decisions', '--json'])
            show.assert_called_once_with([])
            cli.main(['decisions', '--history', '--json'])
            self.assertEqual(show.call_args.args[0], [historical])
        self.assertEqual(self.registry.pending(), before)
        Flow(self.registry.db, 'draft', self.field.revision, self.field.base,
             {'develop': Action(lambda _: Result({}))}, window=ProviderWindow(self.registry.db.parent))
        self.assertFalse(inbox(self.report(self.field.revision)))

    def test_unstarted_proposals_require_both_immutable_declarations_and_matching_source(self):
        self.measure(self.field, 'passed')
        self.proposal()
        for name, revision, base in (('other-version', 'e'*40, self.field.base),
                                     ('other-base', self.field.revision, 'f'*40)):
            self.registry.put(Plan(name, revision, 'proposals', topics=['M1-SAVE'],
                                   observation=self.field.name, base=base, contract='d'*64))
        with patch.object(ledger, 'BASE', self.field.base), self.registry.pool.transaction() as c:
            self.assertEqual(set(ledger.unstarted_proposals(c)), {'draft'})
            for sql in ("UPDATE flow_plan SET stamp='bad' WHERE name='draft'",
                        "UPDATE flow_plan SET stamp='bad' WHERE name='field'",
                        "DELETE FROM flow_plan WHERE name='field'",
                        "UPDATE flow_run SET revision='other' WHERE name='field'",
                        "UPDATE flow_run SET base='other' WHERE name='field'",
                        "INSERT INTO flow_edge VALUES('draft','field')"):
                with self.subTest(sql=sql):
                    c.execute('SAVEPOINT mutation')
                    c.execute(sql)
                    self.assertFalse(ledger.unstarted_proposals(c))
                    c.execute('ROLLBACK TO mutation')
                    c.execute('RELEASE mutation')

    def test_failed_measurement_requires_diagnosis_and_a_separate_review_after_retest(self):
        self.measure(self.field, 'failed')
        blocked = {self.review.name: {self.field.name: 'incomplete'}}
        self.assertEqual(self.registry.blocked(), blocked)
        self.assertFalse(self.registry.pending())
        new = Plan('recheck', self.field.revision, topics=self.field.topics, base=self.field.base)
        self.registry.put(new)
        self.registry.put(make('review-again', new))
        self.measure(new, 'passed')
        row, = inbox(self.report('c'*40))
        self.assertEqual((row['stage'], row['keys'], row['blocked']), ('failed', ['case'], ['assess']))
        self.assertIn('flow show', row['summary'])
        self.assertNotIn('private detail', json.dumps(row))
        self.assertEqual(self.registry.blocked(), blocked)
        self.assertEqual(self.registry.pending(), ['review-again'])
        with self.assertRaises(Halt):
            self.registry.load(self.review.name)

    def test_unstarted_pair_is_historical_only_after_a_revision_change(self):
        dispatch=self.report(self.field.revision)['dispatch']
        self.assertEqual(dispatch['unstarted'],1)
        self.assertFalse(dispatch['no_pending'])
        self.assertTrue(self.report('c'*40)['dispatch']['idle'])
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
