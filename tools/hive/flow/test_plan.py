"""Exercise the read-only plan with a small product catalog and a pinned source tree."""
from contextlib import redirect_stdout
from io import StringIO
import json
import unittest
from unittest.mock import patch

import cli
import field_suite
import ledger


def task(key, status='部分完成', *, feature='F', after=(), priority='P0'):
    return dict(id=key, title='任务'+key, feature=feature, source='来源'+key, status=status, priority=priority,
                dependencies=list(after), value='用户价值'+key, requirement='行为'+key,
                platforms='Linux', acceptance='验收'+key, next='继续'+key, limits='边界'+key)


class PlanTests(unittest.TestCase):
    def setUp(self):
        self.sha='a'*40
        self.rows=[
            task('done','已验证'), task('A',after=['done']), task('Z','开发中'),
            task('B',feature='G'), task('C','待开发',priority='P2'),
            task('D','验收失败'), task('V','待验证'), task('Q','待分析'),
            task('wait',after=['A']), task('later',after=['wait']),
            task('device','已阻塞'), task('both','已阻塞',after=['A']),
        ]
        self.features=[dict(id=k,title='功能'+k,domain='DOM-A',status={},contracts=['CTR-'+k],spec_path=None)
                       for k in ('F','G')]
        self.reads=[]
        self.enterContext(patch.object(ledger,'git',self.read))
        self.enterContext(patch.object(field_suite,'CASES',{
            'second':('A','unittest','online.py'), 'first':('A','unittest','online.py'),
            'gone':('Z','unittest','removed.py'), 'closed':('done','unittest','closed.py'),
        }))

    def read(self,repo,*args):
        self.reads.append(args[0])
        if args==('rev-parse','HEAD'):return self.sha
        if args==('show',self.sha+':docs/product/catalog.json'):
            return json.dumps(dict(features=self.features,delivery=dict(tasks=self.rows,resume=[])))
        self.assertEqual(args[:5],('ls-tree','-r','--name-only',self.sha,'--'))
        self.assertEqual(set(args[5:]),{'online.py','removed.py'})
        return 'online.py'

    def run_plan(self,*options):
        out=StringIO()
        with redirect_stdout(out):
            self.assertEqual(cli.main(['plan',*options]),0)
        return json.loads(out.getvalue()) if '--json' in options else out.getvalue()

    def test_workload_counts_only_dispatchable_groups_and_distinct_owners(self):
        import development
        groups={'first':('A','first',('a.ts',)), 'second':('A','second',('b.ts',)),
                'third':('B','third',('c.ts',))}
        with patch.object(development,'ready_topics',return_value={'A','B','Z'}), \
                patch.object(development,'available',return_value=(groups,{'Z':'unavailable'})):
            plan=self.run_plan('--batches','--json')
            self.assertNotIn('selection_reasons',plan)
            self.assertEqual(plan['workload'],dict(groups=3,tasks=2,by_task={'A':{'groups':2},'B':{'groups':1}}))
            self.assertGreater(plan['task_count'],2)
            excluded=plan['outside_workload']
            self.assertEqual(excluded['invalid_scope'],['Z'])
            self.assertEqual(excluded['unregistered'],['C'])
            self.assertEqual(excluded['diagnose'],['D'])
            self.assertEqual(excluded['verify'],['V'])
            self.assertEqual(excluded['analyze'],['Q'])
            self.assertEqual(excluded['environment'],['device'])
            self.assertCountEqual(excluded['dependencies'],['wait','later','both'])
            self.assertNotIn('unchanged',excluded)
            self.assertEqual(sum(map(len,excluded.values()))+2,plan['task_count'])
            self.assertIn('可派实施 3 组，涉及 2 项交付任务',self.run_plan('--batches'))
            with patch.object(development,'changed',return_value={}):
                filtered=self.run_plan('--batches','--json','--since','b'*40)
            self.assertNotIn('selection_reasons',filtered)
            self.assertEqual(filtered['task_count'],plan['task_count'])
            self.assertEqual(filtered['workload'],dict(groups=0,tasks=0,by_task={}))
            self.assertEqual(filtered['outside_workload'],dict(excluded,unchanged=['A','B']))

    def test_history_filters_only_implementation_and_keeps_pending_and_regression_rows(self):
        import development
        from test_development_summary import inbox
        groups={'first':('A','first',('a.ts',)), 'second':('A','second',('b.ts',))}
        snapshot=inbox('prior',('A','first','covered','covered'))
        with patch.object(development,'ready_topics',return_value={'A'}), \
                patch.object(development,'available',return_value=(groups,{})), \
                patch('development_summary.historical',return_value=snapshot), \
                patch('development.require_ancestor'), patch('development.changed',return_value={}):
            plan=self.run_plan('--batches','--ready','--prior-inbox','prior.json','--json')
            text=self.run_plan('--batches','--ready','--prior-inbox','prior.json')
        self.assertEqual(plan['task_count'],len(self.run_plan('--ready','--json')))
        self.assertEqual(plan['workload']['groups'],1)
        self.assertEqual(plan['unchanged']['first']['name'],'prior')
        self.assertEqual(plan['selection_reasons'],dict(unseen=['second'],missing=[],recheck=[]))
        group=next(b for b in plan['batches'] if 'A' in b['implementation'])
        self.assertEqual(list(group['implementation']['A']),['second'])
        self.assertEqual(group['regressions']['A'],['first','second'])
        self.assertIn('first covered prior',text)
        self.assertNotIn('A',[task for tasks in plan['outside_workload'].values() for task in tasks])
        self.assertNotIn('dependencies',plan['outside_workload'])
        self.assertIn('本轮未选入实施 6 项',text)
        self.assertLess(text.index('未登记实施组'),text.index('first covered prior'))

    def test_selection_reasons_partition_current_cases_by_latest_matching_visit(self):
        import development
        from test_development_summary import inbox
        groups={case:('A',case,(case+'.ts',)) for case in ('retry','new','moved','same','changed')}
        old=inbox('before',('A','retry','implement','assemble'),('B','moved','covered','covered'),
                  ('A','changed','covered','covered'),('A','gone',None,'blocked'))
        recent=inbox('recent',('A','same','blocked','blocked'),('A','retry',None,'blocked'))
        args=('--batches','--prior-inbox','before','--prior-inbox','recent')
        with patch.object(development,'ready_topics',return_value={'A'}), \
                patch.object(development,'available',return_value=(groups,{})), \
                patch('development_summary.historical',side_effect=[old,recent]*2), \
                patch('development.require_ancestor'), \
                patch('development.changed',return_value={'changed':groups['changed']}) as compare:
            plan=self.run_plan(*args,'--json')
            text=self.run_plan(*args)
        self.assertEqual(compare.call_count,2)  # one comparison per invocation, even for two snapshots
        self.assertEqual(plan['selection_reasons'],dict(unseen=['moved','new'],missing=['retry'],recheck=['changed']))
        self.assertEqual(plan['workload']['groups'],4)
        self.assertEqual(list(plan['unchanged']),['same'])
        self.assertIn('快照未登记 2 组 moved new',text)
        self.assertIn('末次缺回执 1 组 retry',text)
        self.assertIn('已有回复需重核 1 组 changed',text)

    def test_original_rows_are_preserved_and_each_pending_task_occurs_once(self):
        old=self.run_plan('--json')
        self.assertEqual(self.reads,['rev-parse','show'])
        self.assertNotIn('limits',old[0])
        self.reads.clear()
        result=self.run_plan('--batches','--json')
        self.assertEqual(self.reads,['rev-parse','show','ls-tree'])
        self.assertEqual(result['revision'],self.sha)
        self.assertEqual(result['task_count'],len(old))
        batches=result['batches']
        self.assertEqual([b['tasks'][0]['rank'] for b in batches],sorted(b['tasks'][0]['rank'] for b in batches))
        rows=sorted((t for b in batches for t in b['tasks']),key=lambda t:t['rank'])
        self.assertEqual([r['rank'] for r in rows],list(range(1,len(old)+1)))
        self.assertEqual([{k:t[k] for k in old[0]} for t in rows],old)
        self.assertNotIn('done',[t['id'] for t in rows])
        first=next(b for b in batches if b['tasks'][0]['id']=='A')
        self.assertEqual([t['id'] for t in first['tasks']],['A','Z'])
        self.assertEqual((first['domain'],first['contracts']),('DOM-A',['CTR-F']))
        self.assertEqual(first['regressions'],{'A':['first','second']})
        self.assertEqual(first['missing_regressions'],['Z'])
        t=first['tasks'][0]
        self.assertEqual(t['dependencies'],['done'])
        self.assertEqual((t['unlocks'],t['critical'],t['downstream']),(['wait','both'],2,3))
        self.assertEqual((t['value'],t['limits'],t['next']),('用户价值A','边界A','继续A'))

    def test_work_and_unmet_conditions_stay_separate(self):
        all_batches=self.run_plan('--batches','--json')['batches']
        groups={t['id']:b for b in all_batches for t in b['tasks']}
        self.assertEqual([groups[k]['work'] for k in ('D','V','Q','A')],['diagnose','verify','analyze','implement'])
        self.assertEqual(groups['D']['risk'],5)
        self.assertEqual(groups['device']['ready'],'environment')
        self.assertEqual(groups['both']['ready'],'dependencies')
        self.assertTrue(groups['both']['environment'])
        self.assertFalse(groups['wait']['environment'])
        self.assertEqual(groups['later']['blocked_by'],['A','wait'])
        self.assertEqual(groups['wait']['blocked_by'],['A'])
        ready=self.run_plan('--ready','--batches','--json')
        self.assertEqual(ready['batches'],[b for b in all_batches if b['ready']=='ready'])
        self.assertEqual(ready['task_count'],len(self.run_plan('--ready','--json')))
        self.assertFalse(any(t['blocked_by'] or t['status']=='已阻塞'
                             for b in ready['batches'] for t in b['tasks']))
        text=self.run_plan('--batches')
        for word in ('DOM-A','来源A','验收排错','集中验证','确认不确定性','业务实施','待前置、缺平台','缺少回归入口',
                     'CTR-F','用户价值A','行为A','验收A','继续A','边界A','Linux'):
            self.assertIn(word,text)

    def test_empty_ready_plan_does_not_invent_regression_work(self):
        self.rows[:]=[task('done','已验证'),task('device','已阻塞'),task('wait',after=['device'])]
        self.assertEqual(self.run_plan('--batches','--ready','--json'),
                         dict(revision=self.sha,task_count=0,batches=[],workload=dict(groups=0,tasks=0,by_task={})))
        self.assertEqual(self.reads,['rev-parse','show'])
        self.rows[:]=[task('done','已验证')]
        self.assertIn('0 批 0 项',self.run_plan('--batches'))
