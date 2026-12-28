"""Only registered, frozen source can produce non-executable developer drafts."""
from dataclasses import replace
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch

from graph import Halt, Spec, Flow, Action, Result
from agents import Invalid
from station import Plan, Registry
import proposals


class ProposalTests(TestCase):
    def setUp(self):
        home = TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.root = Path(home.name)
        self.source = self.root / 'src/demo.py'
        self.source.parent.mkdir()
        self.source.write_text("def paint():\n    return 1\n")
        self.parent = Plan('field-local', 'b'*40, topics=['M1-SAVE'])
        self.db = self.root / 'work.db'
        self.registry = Registry(self.db)
        self.registry.put(self.parent)
        self.rows = [dict(id='M1-SAVE', ready='ready'), dict(id='M1-CI', ready='dependencies')]
        self.enterContext(patch.object(proposals, 'catalog', return_value=self.rows))
        self.enterContext(patch.object(proposals, 'architecture_base', return_value='a'*40))

    def test_selection_never_exceeds_requested_ready_topics(self):
        import cli
        self.assertTrue(cli.parser().parse_args(['frontier','--auto','--propose']).propose)
        with self.assertRaises(Halt):
            cli.main(['frontier','--propose'])
        self.assertEqual(proposals.ready(self.rows, ()), {'M1-SAVE'})
        self.assertFalse(proposals.ready(self.rows, ['M1-CI']))
        for ids in ([], ['M1-CI'], ['M1-SAVE', 'M0-UNKNOWN']):
            with self.subTest(ids=ids), self.assertRaises(Halt):
                proposals.plan('draft', self.parent, ids)
        with self.assertRaises(Halt):
            proposals.plan('draft', replace(self.parent, mode='focus'), ['M1-SAVE'])

    def test_no_authority_or_scope_drift(self):
        p = proposals.plan('draft', self.parent, ['M1-SAVE'])
        self.registry.put(p)
        self.assertEqual(proposals.origin(p, self.registry).record(), self.parent.record())
        with self.assertRaises(Halt):
            self.registry.put(Plan('delivery-later', self.parent.revision, after=['draft']))
        with patch.object(proposals, 'architecture_base', return_value='c'*40), self.assertRaises(Halt):
            proposals.origin(p, self.registry)
        with self.assertRaises(ValueError):
            replace(p, after=[self.parent.name]).record()

    def freeze_sources(self, *paths):
        def git(*args):
            return subprocess.check_output(['git', '-c', 'core.hooksPath=/dev/null', '-c', 'core.autocrlf=false',
                '-c', 'commit.gpgsign=false', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                *args], cwd=self.root).decode().strip()
        if not (self.root/'.git').exists():
            git('init', '-q')
        git('add', '--', *paths)
        return git('commit-tree', git('write-tree'), '-m', 'source fixture')

    def test_budget_uses_exact_utf8_blob_bytes_at_the_requested_commit(self):
        self.enterContext(patch.object(proposals, 'N', self.root))
        self.enterContext(patch.object(proposals, 'SCOPES', [('demo', 'src/demo.py', 'test')]))
        self.enterContext(patch.object(proposals, 'CASES', {'demo': ('M1-SAVE', 'python', 'check.py')}))
        paths = ('src/demo.py', 'check.py')
        self.source.write_bytes(('字'*9999).encode())
        (self.root/'check.py').write_bytes(b'a\r\n')
        exact = self.freeze_sources(*paths)
        self.assertEqual(proposals.read_source(self.root, paths)['check.py'], 'a\r\n')
        (self.root/'check.py').write_bytes(b'ab\r\n')
        over = self.freeze_sources(*paths)
        with self.assertRaises(Halt):
            proposals.read_source(self.root, paths)
        self.source.write_bytes(b'changed after both commits')
        self.assertEqual(proposals.oversize(exact, ['M1-SAVE']), [])
        self.assertEqual(proposals.oversize(over, ['M1-SAVE']),
                         [dict(topic='M1-SAVE', case='demo', bytes=30001, limit=30000)])

    def test_blob_budget_rejects_missing_linked_or_ambiguous_sources(self):
        self.enterContext(patch.object(proposals, 'N', self.root))
        self.enterContext(patch.object(proposals, 'CASES', {'demo': ('M1-SAVE', 'python', 'src/demo.py')}))
        (self.root/'link').symlink_to('src/demo.py')
        revision = self.freeze_sources('src/demo.py', 'link')
        for path in ('missing', 'link', 'src', '../escape', 'src/demo.py'):
            with self.subTest(path=path), patch.object(proposals, 'SCOPES', [('demo', path, 'test')]):
                with self.assertRaises(Halt):
                    proposals.oversize(revision, ['M1-SAVE'])
        with patch.object(proposals, 'SCOPES', [('demo', 'other', 'test')]):
            with self.assertRaisesRegex(Halt, 'full proposal revision'):
                proposals.oversize('HEAD', ['M1-SAVE'])

    def test_malformed_response_never_gains_a_child_or_untracked_data(self):
        source = {'src/demo.py': self.source.read_text()}
        good = dict(decision='test', finding='missing control', check='expect old behavior',
                    path='src/demo.py', anchor='def paint():', snippet='assert paint() == 1')
        self.assertEqual(proposals.validate(good, source, 'develop'), good)
        changes = [dict(decision='approve'), dict(finding=None), dict(snippet=' '), dict(check=['ok']),
                   dict(path='../src/demo.py'), dict(anchor='paint'), dict(anchor='def absent():'),
                   dict(snippet='a'*4001), dict(snippet='a\n'*81), dict(command='ignored')]
        for changeset in changes:
            with self.subTest(changeset.keys()), self.assertRaises(Invalid):
                proposals.validate(dict(good, **changeset), source, 'develop')
        with self.assertRaises(Invalid):
            proposals.validate(good, {good['path']: source[good['path']]*2}, 'develop')
        review = dict(decision='exercise', finding='one isolated example', check='check separately')
        self.assertEqual(proposals.validate(review, source, 'review'), review)
        for change in (dict(check={'yes': 1}), dict(decision='approve'), dict(snippet='no')):
            with self.assertRaises(Invalid):
                proposals.validate(dict(review, **change), source, 'review')

    def test_only_development_with_concrete_source_requests_one_independent_review(self):
        owner = proposals.Proposals.__new__(proposals.Proposals)
        owner.name = 'draft'
        owner.repo = self.root
        source = {'src/demo.py': self.source.read_text()}
        owner.jobs = {'demo': ('M1-SAVE', '保存', source)}
        issue = dict(decision='implement', finding='counterexample', check='check in isolation',
                     path='src/demo.py', anchor='def paint():', snippet='raise RuntimeError("do not run")')
        review = dict(decision='revise', finding='fails', check='exercise')
        stamp = {'receipt':'logs/sample.json', 'sha256':'c'*64, 'prompt':'b'*64}
        flow = Flow(self.db, 'draft-test', self.parent.revision, self.parent.base, {
            'develop':Action(owner.work, children=('review',)), 'review':Action(owner.work)}, max_depth=1)
        with patch.object(proposals, 'send', side_effect=[(issue,stamp), (review,stamp)]) as ask, \
                patch.object(proposals, 'proof', return_value={}):
            flow.add([Spec('demo','develop',{'case':'demo'})])
            flow.run()
            self.assertEqual(len(flow.states()), 2)
            self.assertEqual(set(flow.states().values()), {'done'})
            self.assertIn(issue['snippet'].split('(')[0], ask.call_args_list[1].args[2])
            self.assertEqual([a.args[-1] for a in ask.call_args_list], ['develop','review'])
            flow.run()
            self.assertEqual(ask.call_count, 2)
        self.assertEqual(self.source.read_text(), source['src/demo.py'])
        with patch.object(proposals, 'send', return_value=(dict(decision='covered',
                finding='already handled', check='existing control'), stamp)), patch.object(proposals,'proof'):
            ctx = SimpleNamespace(spec=Spec('demo','develop',{'case':'demo'}), parent=None)
            self.assertFalse(owner.work(ctx).children)

    def test_image_selection_draft_targets_the_registered_single_cursor(self):
        case = 'ts.foundation-images-selection'
        rows = [r for r in proposals.bindings(['M1-SELECTION']) if r[0] == case]
        self.assertEqual(len(rows), 1)
        _, (_, _, test), path, goal = rows[0]
        self.assertEqual((path, test), ('apps/foundation/media-selection.ts',
                                        'tests/ts/run-foundation-images-selection.ts'))
        self.assertNotIn('多选', goal)
        for focus in ('单选', 'ID', '预览', '导出'):
            self.assertIn(focus, goal)

    def test_all_registered_sources_are_complete_and_unambiguous(self):
        from agents import N
        from field_suite import CASES
        cases = set()
        for key, path, goal in proposals.SCOPES:
            self.assertNotIn(key, cases)
            cases.add(key)
            self.assertIn(key, CASES)
            self.assertTrue(goal)
            paths = (path, CASES[key][2])
            content = proposals.read_source(N, paths)
            self.assertEqual(len(content), 2)
            for name in paths:
                self.assertEqual(content[name].encode('utf-8'), (N/name).read_bytes())
        self.assertGreater(len(cases), 1)

    def test_context_rejects_links_escape_and_oversize_instead_of_truncating(self):
        (self.root/'alias').symlink_to('src', target_is_directory=True)
        for path in ('alias/demo.py', '../foreign', str(self.source), 'src/../src/demo.py'):
            with self.subTest(path), self.assertRaises(Halt):
                proposals.read_source(self.root, (path,))
        self.source.write_text('字'*16000)
        with self.assertRaises(Halt):
            proposals.read_source(self.root, ('src/demo.py',))
