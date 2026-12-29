"""Independent checks for read-only matching of drafts, reviews and measured cases."""
from dataclasses import replace
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

from graph import Action, Flow, Halt, Result, Spec
from station import Plan, Registry
import proposal_inbox as inbox
import proposals


class ProposalInbox(TestCase):
    key = 'ts.board-list'
    revision = 'b' * 40

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.db = self.root / 'db'
        self.registry = Registry(self.db)
        self.parent = Plan('borrowed', self.revision, topics=['M1-DEBUG'])
        self.registry.put(self.parent)
        self.topic, _, self.test = proposals.CASES[self.key]
        self.item = dict(id=self.topic, ready='ready', title='列表', acceptance='刷新')
        scope = [(self.key, 'src/list.ts', '保持选中')]
        self.enterContext(patch.object(proposals, 'architecture_base', return_value='a'*40))
        self.enterContext(patch.object(inbox, 'N', self.root))
        self.enterContext(patch('ledger.I', self.root))
        self.head = self.revision
        self.dirty = ''
        self.enterContext(patch.object(inbox, 'git', side_effect=lambda repo, cmd, arg:
                                       self.head if cmd == 'rev-parse' else self.dirty))
        for module in (inbox, proposals):
            self.enterContext(patch.object(module, 'catalog', return_value=[self.item]))
            self.enterContext(patch.object(module, 'SCOPES', scope))
        self.batch = proposals.plan('dev', self.parent, [self.topic])
        self.registry.put(self.batch)
        self.source = {'src/list.ts': 'function choose() {}\n', self.test: 'test("select")\n'}
        for path, text in self.source.items():
            target = self.root / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text)

    def save(self, file, obj):
        path = self.root / 'logs' / file
        path.parent.mkdir(parents=True, exist_ok=True)
        raw = json.dumps(obj).encode()
        path.write_bytes(raw)
        return dict(path=str(path.relative_to(self.root)), sha256=hashlib.sha256(raw).hexdigest())

    def field(self, name='actual', *, revision=None, verdict='passed', path=None):
        field = replace(self.parent, name=name, topics=[self.topic], revision=revision or self.revision)
        self.registry.put(field)
        skipped = verdict == 'skipped'
        item = dict(case=self.key, task=self.topic, path=path or self.test, platform='local',
                    tests=2, skips=int(skipped), exit=0, verdict=verdict, evidence=self.save(name+'/log', 'ok'))
        report = dict(revision=field.revision, base=field.base, cases={self.key:[item]}, outcomes={self.key:verdict})
        summary = dict(counts={verdict:1}, failed=[self.key] if verdict == 'failed' else [],
                       skipped=[self.key] if skipped else [],
                       evidence=self.save(name+'/report', report))
        flow = Flow(self.db, name, field.revision, field.base, {'aggregate':Action(lambda _:Result(summary))})
        flow.add([Spec('summary', 'aggregate')])
        flow.run()

    def drafts(self, *, bad=None, review='exercise', decision='implement'):
        def work(ctx):
            role = ctx.spec.role
            developer = role == 'develop'
            edited = developer and decision != 'blocked'
            proposal = dict(decision=decision if developer else review, finding='private result', check='private check')
            if edited:
                proposal.update(path='src/list.ts', anchor='function choose() {}', snippet='ignored()')
            body = proposals.prompt(proposals.description(self.item, '保持选中'), self.source, ctx.parent)
            prompt = f"{proposals.CONTRACT}\n基线 {self.batch.base} 候选 {self.revision}\n{body}"
            sha = hashlib.sha256(prompt.encode()).hexdigest()
            base = 'flow-artifacts/dev/' + ('a' if developer else 'b') * 32
            output = self.save(base + '.json', proposal)
            stamp = dict(role=role, exit=0, prompt_sha256=sha)
            result = dict(task=self.topic, case=self.key, proposal=proposal, opinion=dict(decision=proposal['decision']),
                          receipt=output['path'], sha256=output['sha256'], prompt=sha,
                          meta=self.save(base + '.meta.json', stamp))
            if bad and not developer:
                result.update(bad)
            child = Spec('independent', 'review', {'case':self.key})
            return Result(result, children=[child] if edited else [])
        flow = Flow(self.db, 'dev', self.revision, self.batch.base,
                    {'develop':Action(work, children=('review',)), 'review':Action(work)}, max_depth=1)
        flow.add([Spec(self.key, 'develop', {'case':self.key})])
        flow.run()

    def inspect(self, case=None):
        return inbox.inspect_batch('dev', case, root=self.root, db=self.db)

    def test_auto_borrows_a_checkout_only_with_matching_prior_cases(self):
        import frontier
        from ledger import snapshot, transition
        # Use the same receipt fixture without an existing proposal reservation.
        self.db = self.root / 'auto.db'
        self.registry = Registry(self.db)
        self.enterContext(patch.object(frontier, 'I', self.root))
        self.enterContext(patch.object(frontier, 'git', side_effect=inbox.git))
        self.enterContext(patch.object(frontier, 'installed', return_value=False))
        sizes = {path: len(text.encode()) for path, text in self.source.items()}
        blobs = self.enterContext(patch.object(proposals, 'blob_sizes', return_value=sizes))
        def preview():
            with snapshot(self.db) as c:
                owners = frontier.occupied(c, self.revision, self.parent.base)
            result = dict(revision=self.revision, reserved=owners, resuming=[], names=[],
                          batches=[dict(topics=['M1-CI'], linux=False)])
            frontier.add_observer(result, self.registry, 'proposals', {self.topic}, workers=1, apply=False)
            return result
        self.field('prior', revision='c'*40)
        self.field('other', path='tools/tests/other.py')
        self.assertFalse(preview()['names'])
        blobs.assert_not_called()
        self.field()
        borrowed = preview()
        blobs.assert_called_once_with(self.revision, set(self.source))
        self.assertEqual(borrowed['proposals']['topics'], [self.topic])
        self.assertEqual(borrowed['proposals']['field'], borrowed['batches'][0]['field'])
        # Every proposed case in the topic needs a match, not just the first.
        extended = [*proposals.SCOPES, ('ts.board-document', 'src/other.ts', '文档')]
        with patch.object(proposals, 'SCOPES', extended), patch.object(inbox, 'SCOPES', extended):
            self.assertFalse(preview()['names'])
        self.field('duplicate')
        self.assertFalse(preview()['names'])
        transition(self.db, 'duplicate', 'pause')
        self.assertTrue(preview()['names'])
        self.field('failed', verdict='failed')
        self.assertFalse(preview()['names'])

    def test_borrowed_tree_does_not_imply_the_case_ran(self):
        self.drafts()
        self.assertEqual(self.inspect()['next_counts'], {'verify-baseline':1})
        self.field('prior', revision='c'*40)
        self.field('other', path='tools/tests/other.py')
        self.assertEqual(self.inspect()['items'][0]['baseline'], [])
        self.field()
        report = self.inspect()
        self.assertNotIn('private', json.dumps(report))
        self.assertNotIn('ignored()', json.dumps(report))
        self.assertEqual(report['next_counts'], {'exercise':1})
        self.assertEqual(report['workload'], dict(groups=1, tasks=1, by_task={
            self.topic:dict(groups=1, next_counts={'exercise':1})}))
        self.assertEqual(report['items'][0]['baseline'],
                         [dict(field='actual', tests=2, skips=0, verdict='passed')])
        detail = self.inspect(self.key)['items'][0]
        self.assertEqual(detail['untrusted_drafts']['develop']['snippet'], 'ignored()')
        with self.assertRaises(Halt):
            self.inspect('unrelated')

    def test_workload_counts_multiple_steps_for_one_owner_without_draft_details(self):
        rows = [dict(task='A', next='assemble', untrusted_drafts='private'),
                dict(task='B', next='blocked'), dict(task='A', next='assemble'),
                dict(task='A', next='covered')]
        self.assertEqual(inbox.workload(rows), dict(groups=4, tasks=2, by_task={
            'A':dict(groups=3, next_counts={'assemble':2, 'covered':1}),
            'B':dict(groups=1, next_counts={'blocked':1})}))

    def test_skips_and_multiple_results_need_a_baseline_check(self):
        self.field('incomplete', verdict='skipped')
        self.drafts()
        self.assertEqual(self.inspect()['next_counts'], {'verify-baseline':1})
        self.field()
        self.assertEqual(self.inspect()['next_counts'], {'verify-baseline':1})

    def test_historical_or_dirty_candidate_never_releases_private_text(self):
        self.drafts()
        for self.head, self.dirty in [('f'*40, ''), (self.revision, ' M src/list.ts')]:
            result = self.inspect()
            self.assertEqual(result['next_counts'], {'inactive':1})
            self.assertEqual(result['items'][0]['review'], 'exercise')
            with self.assertRaises(Halt):
                self.inspect(self.key)

    def test_changed_logs_and_source_fail_closed(self):
        self.field()
        self.drafts()
        folder = self.root / 'logs/flow-artifacts/dev'
        for path in [self.root/'logs/actual/log', folder/('a'*32+'.json'),
                     folder/('b'*32+'.meta.json'), self.root/self.test]:
            with self.subTest(path=path):
                raw = path.read_bytes()
                path.write_bytes(raw + b' ')
                with self.assertRaises(Halt):
                    self.inspect(self.key)
                path.write_bytes(raw)
        self.assertEqual(self.inspect()['next_counts'], {'exercise':1})

    def test_unrelated_review_cannot_be_paired_by_order(self):
        self.drafts(bad={'case':'other'})
        with self.assertRaises(Halt):
            self.inspect()

    def test_foreign_path_is_rejected(self):
        self.drafts(bad={'receipt':'logs/flow-artifacts/dev/../dev/' + 'b'*32 + '.json'})
        with self.assertRaises(Halt):
            self.inspect()

    def test_prompt_mismatch_prevents_detail_access(self):
        self.drafts(bad={'prompt':'c'*64})
        with self.assertRaises(Halt):
            self.inspect(self.key)

    def test_failed_case_is_not_hidden_by_a_sibling_pass(self):
        self.field('failed', verdict='failed')
        self.field('passed')
        self.drafts()
        result = self.inspect()
        self.assertEqual(result['items'][0]['failed_fields'], ['failed'])
        self.assertEqual(result['next_counts'], {'verify-baseline':1})

    def test_invalid_plan_stamp_blocks_all_inbox_output(self):
        self.drafts()
        with self.registry.pool.transaction() as c:
            c.execute("UPDATE flow_plan SET stamp='changed' WHERE name='dev'")
        with self.assertRaises(Halt):
            self.inspect()

    def test_missing_assignment_does_not_create_review(self):
        self.drafts(decision='blocked')
        item = self.inspect()['items'][0]
        self.assertIsNone(item['review'])
        self.assertEqual(item['next'], 'blocked')

    def test_revise_does_not_become_an_experiment_with_a_green_field(self):
        self.drafts(review='revise')
        self.field()
        self.assertEqual(self.inspect()['next_counts'], {'revise':1})

    def test_review_in_flight_keeps_its_parent_answer_visible(self):
        self.drafts()
        with self.registry.pool.transaction() as c:
            c.execute("UPDATE job SET state='waiting' WHERE role='develop'")
            c.execute("UPDATE job SET state='running', result=NULL WHERE role='review'")
        item = self.inspect()['items'][0]
        self.assertEqual(item['develop'], 'implement')
        self.assertIsNone(item['review'])
        self.assertEqual(item['next'], 'await-review')

    def test_review_blocked_does_not_wait_forever_or_pass(self):
        self.drafts()
        with self.registry.pool.transaction() as c:
            c.execute("UPDATE job SET state='blocked' WHERE role='develop'")
            c.execute("UPDATE job SET state='blocked', result=NULL WHERE role='review'")
        self.assertEqual(self.inspect()['next_counts'], {'blocked':1})

    def test_drafts_do_not_expand_a_paired_review(self):
        self.drafts()
        with self.assertRaises(Halt):
            inbox.inspect_batch('dev',drafts=True,root=self.root,db=self.db)
        with self.assertRaises(Halt):
            inbox.inspect_batch('dev',diffs=True,root=self.root,db=self.db)

    def test_cli_single_case_is_explicit(self):
        import cli
        options = cli.parser().parse_args(['proposals','dev'])
        self.assertIsNone(options.case)
        self.assertFalse(options.drafts)
        options = cli.parser().parse_args(['proposals','dev','--case',self.key])
        self.assertEqual((options.name, options.case), ('dev', self.key))
