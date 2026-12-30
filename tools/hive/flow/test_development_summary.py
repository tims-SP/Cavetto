"""Group returns, repeat coverage and catalog verification are independent."""
from collections import Counter
from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

import cli
from development_summary import historical, render, summarize
from graph import Halt
from proposal_inbox import receipt_progress, workload


def inbox(name, *rows):
    items = [dict(task=task, case=key, develop=answer, next=step) for task,key,answer,step in rows]
    return dict(name=name, revision='a'*40, mode='develop', state='open', current=True,
                items=items, next_counts=dict(Counter(v['next'] for v in items)),
                receipts=receipt_progress(items), workload=workload(items), timing=None)


class DevelopmentSummaryTests(TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name)/'prior.json'
        self.current = inbox('today', ('A','ready','implement','assemble'),
                             ('B','held','implement','assemble'), ('B','open',None,'await-developer'))
        self.prior = inbox('before', ('A','ready','blocked','blocked'),
                           ('C','other','covered','covered'), ('C','absent',None,'blocked'))
        self.product = dict(total=4, verified=1, pending=3, by_readiness={'ready':3})
        self.read = self.enterContext(patch('development_summary.catalog_progress',return_value=self.product))

    def test_partial_handoff_and_distinct_groups_from_public_snapshots(self):
        old = {k:v for k,v in self.prior.items() if k not in ('workload','receipts','timing')}
        self.path.write_text(json.dumps(old))
        out = StringIO()
        with patch('proposal_inbox.inspect_batch',return_value=self.current) as inspect, redirect_stdout(out):
            self.assertEqual(cli.main(['proposals','today','--summary','--json','--prior-inbox',str(self.path)]),0)
        inspect.assert_called_once_with('today',None,drafts=False,diffs=False,summary=True)
        self.read.assert_called_once_with(self.current['revision'], since=None)
        result = json.loads(out.getvalue())
        self.assertEqual(result['catalog'], self.product)
        self.assertEqual(result['receipts']['preview'], {'A':['ready']})
        self.assertEqual(result['receipts']['missing'], {'B':['open']})
        self.assertIsNone(result['timing'])
        self.assertEqual(result['totals'], dict(
            batches=2, task_appearances=4, tasks=3, registered=6, received=4, distinct_groups=3,
            repeat_replies=1, mean_tasks=2, mean_replies=2,
            next_counts={'blocked':1,'assemble':2,'covered':1},
            distinct_by_next={'blocked':1,'assemble':2,'covered':1}))
        text = render(result)
        self.assertIn('1/4',text)
        self.assertIn('ready',text)
        self.assertNotIn('held',text)
        self.assertNotIn('absent',text)

    def test_last_visit_is_exclusive_and_does_not_reuse_an_old_answer(self):
        self.path.write_text(json.dumps(self.prior))
        middle = self.path.with_name('middle.json')
        middle.write_text(json.dumps(inbox('middle', ('A','ready','covered','covered'),
                                           ('C','other','blocked','blocked'),
                                           ('B','open','implement','assemble'),
                                           ('D','held','covered','covered'))))
        result = summarize(self.current, [self.path, middle])
        # A's current proposal wins. B's missing reply replaces its proposal.
        # D has a separate task despite sharing the 'held' case with B.
        self.assertEqual(result['last_by_group'], dict(groups=6, implement=2, covered=1, blocked=1, missing=2))
        self.assertEqual(result['totals']['received'], 8)
        self.assertEqual(result['totals']['next_counts']['assemble'], 3)
        text = render(result)
        self.assertIn('建议实现 2 组', text)
        self.assertIn('无回复 2 组', text)
        self.assertNotIn('absent', text)
        reversed_history = summarize(self.current, [middle, self.path])
        self.assertEqual(reversed_history['totals'], result['totals'])
        self.assertEqual(reversed_history['last_by_group'],
                         dict(groups=6, implement=2, covered=2, blocked=0, missing=2))

    def test_comparison_uses_the_registered_baseline_only(self):
        baseline = 'b'*40
        self.path.write_text(json.dumps(dict(self.prior, revision='c'*40, since='d'*40)))
        self.product['changes'] = dict(since=baseline, newly_verified=['A','Z'], reopened=['B'],
                                       added=['NEW'], removed=[])
        data = summarize(dict(self.current, since=baseline), [self.path])
        self.read.assert_called_once_with(self.current['revision'], since=baseline)
        text = render(data)
        self.assertIn(baseline, text)
        self.assertIn('派发前', text)
        self.assertIn('新增验收通过 2 项  A, Z', text)
        self.assertIn('重新待验收 1 项  B', text)
        self.assertIn('移除任务 0 项', text)

    def test_catalog_transitions_require_shared_ids(self):
        from ledger import catalog_progress
        def snapshot(keys, waiting):
            rows = [dict(id=k, ready='ready') for k in waiting]
            return rows, None, dict.fromkeys(keys), []
        old = snapshot('ABCDEF', 'DFBA')
        new = snapshot('ABCDGH', 'ACG')
        def read(repo, rev):
            return {'a'*40:new, 'b'*40:old}[rev]
        with patch('ledger._read_catalog', side_effect=read):
            now = catalog_progress('a'*40)
            self.assertNotIn('changes', now)
            result = catalog_progress('a'*40, since='b'*40)
        self.assertEqual(result.pop('changes'), dict(since='b'*40, newly_verified=['B','D'],
                         reopened=['C'], added=['G','H'], removed=['E','F']))
        self.assertEqual(result, now)
        self.assertEqual(now, dict(total=6, verified=3, pending=3, by_readiness={'ready':3}))

    def test_legacy_mode_and_case_only_scheduler_failure_do_not_count_as_batches(self):
        with patch('proposal_inbox.inspect_batch',return_value={'items':[]}):
            self.assertRaises(Halt,cli.main,['proposals','legacy','--summary'])
        single = inbox('failed', ('A','absent',None,'blocked'))
        self.path.write_text(json.dumps(single))
        self.assertEqual(historical(self.path),single)
        # A --case lookup for an early scheduling failure has no private
        # proposal text either. Only the whole inbox has a receipt summary.
        for field in ('timing','receipts'):
            single.pop(field)
        self.path.write_text(json.dumps(single))
        self.assertRaises(Halt,historical,self.path)
        self.read.assert_not_called()

    def test_reject_duplicate_batch_and_ambiguous_or_private_history(self):
        self.path.write_text(json.dumps(self.prior))
        self.assertRaises(Halt,summarize,self.current,[self.path,self.path])
        self.assertRaises(Halt,summarize,dict(self.current,current=False),[])
        private = dict(self.prior['items'][0], untrusted_preview={'finding':'private'})
        for change in (dict(current=False), dict(state='retired'), dict(mode='proposals'),
                       dict(next_counts={'blocked':3}), dict(receipts={}), dict(workload=None),
                       dict(items=[private]), dict(items=self.prior['items']*2),
                       dict(cases=['other']), dict(cases={'ready':1,'other':1,'absent':1}),
                       dict(workload=dict(self.prior['workload'],groups=3.0)),
                       dict(timing='private'), dict(since='HEAD'), dict(revision='bad'), self.current):
            self.path.write_text(json.dumps({**self.prior, **change}))
            with self.assertRaises(Halt) as error:
                historical(self.path)
            self.assertNotIn('private', str(error.exception))
        self.path.write_text('{"name":"a","name":"b"}')
        self.assertRaises(Halt,historical,self.path)
        self.assertRaises(Halt,cli.main,['proposals','today','--prior-inbox',str(self.path)])
        self.read.assert_not_called()
