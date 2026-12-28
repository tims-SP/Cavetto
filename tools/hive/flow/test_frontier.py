"""Concurrent coordinators must not create duplicate work or issue partial tickets."""
import tempfile,unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from dataclasses import replace
from frontier import occupied,choose,pairs,reserve,Halt,CASES
from station import Registry,Plan
from ledger import snapshot
from unittest.mock import patch

class LocalWorkerLimit(unittest.TestCase):
    def test_linux_uses_affinity_and_the_tightest_visible_cpu_quota(self):
        from frontier import effective_workers
        from graph import LIMIT
        files={'/proc/self/cgroup':'0::/pool/job\n'}
        def read(path):
            if path.as_posix() not in files:raise FileNotFoundError
            return files[path.as_posix()]
        with patch('sys.platform','linux'),patch.object(Path,'read_text',read),\
                patch('os.sched_getaffinity',create=True) as affinity:
            affinity.return_value=range(64)
            self.assertEqual(effective_workers(),LIMIT)
            files['/sys/fs/cgroup/cpu.max']='max 100000'
            files['/sys/fs/cgroup/pool/cpu.max']='490000 100000'
            files['/sys/fs/cgroup/pool/job/cpu.max']='700000 100000'
            self.assertEqual(effective_workers(),4)
            affinity.return_value=range(2)
            self.assertEqual(effective_workers(),2)
            with patch.object(Path,'read_text',side_effect=PermissionError):
                self.assertEqual(effective_workers(),1)
            for value in ('50000 100000','400000 0','broken'):
                files['/sys/fs/cgroup/cpu.max']=value
                self.assertEqual(effective_workers(),1)

    def test_unavailable_affinity_uses_process_count_then_a_single_worker(self):
        from frontier import effective_workers
        with patch('sys.platform','darwin'),patch('os.sched_getaffinity',side_effect=OSError,create=True),\
                patch('os.process_cpu_count',side_effect=[3,None],create=True),patch.object(Path,'read_text') as read:
            self.assertEqual(effective_workers(),3)
            self.assertEqual(effective_workers(),1)
            read.assert_not_called()

class ProposalBoundary(unittest.TestCase):
    def setUp(self):
        self.rows=[dict(id=t,risk=4,unlocks=[],critical=1,downstream=1,ready='ready') for t in 'ABC']
        self.cases={t+str(i):(t,'test','unused') for t,n in zip('ABC',(4,2,2)) for i in range(n)}
        self.enterContext(patch('frontier.MAX_WIDTH',4))
        self.enterContext(patch('proposals.oversize',return_value=[]))
        self.ready=self.enterContext(patch('proposals.ready',return_value=set('ABC')))

    def select(self,**options):
        from frontier import CHECKOUT_MIB
        return choose(self.rows,{},cases=self.cases,width='auto',groups=2,available_mib=CHECKOUT_MIB,**options)

    def test_replacing_a_large_proposal_with_two_small_ones_still_leaves_a_tail(self):
        original=self.select()
        self.assertEqual([b['topics'] for b in original['batches']],[['A'],['B','C']])
        self.assertEqual(self.select(proposal_revision='a'*40),original)

    def shared_proposal(self):
        self.rows.append(dict(self.rows[0],id='D',risk=5))
        self.cases['D0']=('D','test','unused')
        self.ready.return_value=set('BCD')

    def test_regrouping_cannot_change_linux_requirements(self):
        self.shared_proposal()
        with patch('platform_choice.LINUX',{'A0'}):
            normal=self.select()
            self.assertEqual([b['linux'] for b in normal['batches']],[True,False])
            self.assertEqual(self.select(proposal_revision='a'*40),normal)
            disabled=self.select(proposal_revision='a'*40,linux=False)
            self.assertEqual(disabled['proposal_order'],dict(earlier=['B','C'],later=['A']))
            self.assertFalse(any(b['linux'] for b in disabled['batches']))

    def test_report_only_advances_with_an_actual_boundary_after_space_recheck(self):
        from frontier import trim
        self.shared_proposal()
        for selected in ([],[0],[0,1]):
            with self.subTest(selected=selected):
                result=self.select(proposal_revision='a'*40)
                self.assertIn('proposal_order',result)
                trim(result,dict(selected=selected))
                self.assertEqual('proposal_order' in result,selected==[0])
                actual=[t for b in result['batches'] for t in b['topics']]
                self.assertCountEqual(actual+result['remaining'],'ABCD')

class Frontier(unittest.TestCase):
    def setUp(self):
        root=tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.path=Path(root.name)/'jobs'
        self.registry=Registry(self.path)
        self.base='5'*40
        self.rev='6'*40
        self.rows=[dict(id=k,risk=r,unlocks=range(n),critical=p,downstream=3,ready=ready) for k,r,n,p,ready in (
            ('M1-CI',5,0,1,'ready'),('M1-SAVE',5,2,1,'ready'),('M1-SHELL',4,7,1,'ready'),
            ('M0-OTHER',4,0,2,'ready'),('M5-SIGN',5,1,1,'dependencies'))]
    def groups(self):
        return list(pairs(self.rev,self.base,choose(self.rows,{},width=1,groups=3)))
    def admit(self,plans):
        return reserve(self.registry,self.rev,self.base,plans)
    def test_risk_and_real_unlocks(self):
        d=choose(self.rows,{},width=2,groups=2)
        self.assertEqual([g['topics'] for g in d['batches']],[['M1-SAVE'],['M1-CI']])
        self.assertEqual(d['remaining'],['M1-SHELL'])
        self.assertEqual(d['held'],{'M5-SIGN':'dependencies'})
        self.assertEqual(d['unregistered'],['M0-OTHER'])
        self.assertEqual(d['batches'][0]['cases'],sum(t=='M1-SAVE' for t,*_ in CASES.values()))
    def test_invalid_limits_or_unknown_topic(self):
        for kw in ({'groups':5},{'width':True},{'width':0},{'topics':['M8-NO']}):
            with self.subTest(**kw),self.assertRaises(ValueError):choose(self.rows,{},**kw)

    def test_profile_pairs_desktop_and_static_web_with_one_review(self):
        self.assert_local_pair('M1-PROFILE', cases=2)

    def test_spidermonkey_uses_the_local_worker_proof_and_its_paired_review(self):
        self.assertEqual(CASES.get('web_worker_proof'),
                         ('M2-SM','unittest','tools/tests/test_web_worker_proof.py'))
        self.assert_local_pair('M2-SM')

    def assert_local_pair(self,topic,cases=1):
        rows=[dict(self.rows[0],id=topic)]
        selection=choose(rows,{},width='auto',local_ready=True)
        self.assertFalse(selection['unregistered'])
        self.assertEqual(selection['batches'],[dict(topics=[topic],cases=cases,linux=False)])
        (field,review),=list(pairs(self.rev,self.base,selection))
        self.assertEqual(tuple(review.topics),(topic,))
        self.assertEqual(tuple(review.after),(field.name,))
        self.admit([(field,review)])
        with snapshot(self.path) as c:
            later=choose(rows,occupied(c,self.rev,self.base))
        self.assertEqual(later['reserved'],{topic:[field.name]})
        self.assertFalse(later['batches'])

    def test_books_and_images_share_one_whole_selection_and_its_review(self):
        topic='M1-SELECTION'
        rows=[dict(self.rows[0],id=topic,risk=6),self.rows[0]]
        plan=choose(rows,{},width=4,groups=1,local_ready=True)
        self.assertEqual(plan['batches'],[dict(topics=[topic],cases=7,linux=False)])
        self.assertEqual(plan['remaining'],['M1-CI'])
        (field,review),=list(pairs(self.rev,self.base,plan))
        self.assertEqual(tuple(field.topics),(topic,))
        self.assertEqual(review.topics,field.topics)
        self.assertEqual(tuple(review.after),(field.name,))
        self.admit([(field,review)])
        with snapshot(self.path) as c:
            later=choose(rows,occupied(c,self.rev,self.base),width='auto')
        self.assertEqual(later['reserved'],{topic:[field.name]})
        self.assertEqual(later['batches'][0]['topics'],['M1-CI'])

    def test_boot_keeps_both_node_and_all_python_checks_in_one_review(self):
        topic='M2-BOOT'
        rows=[dict(self.rows[0],id=topic,risk=6),self.rows[0]]
        selection=choose(rows,{},width=7,groups=1,local_ready=True)
        self.assertEqual(selection['batches'],[dict(topics=[topic],cases=9,linux=False)])
        self.assertEqual(selection['remaining'],['M1-CI'])
        (field,review),=list(pairs(self.rev,self.base,selection))
        self.assertEqual(tuple(review.after),(field.name,))
        self.assertEqual({key for key,row in CASES.items() if row[0] in review.topics},{
            'web_rendering','preview_startup','preview_startup_diagnostics','preview_input_timing','preview_startup_state',
            'browser_metrics','panel_cost','node.preview_preparation','node.web_startup'})

    def test_local_ready_defers_whole_topic_only_when_registered_tool_is_missing(self):
        from unittest.mock import patch
        topic='M3-PICKER'
        rows=[dict(self.rows[0],id=topic)]
        self.assertEqual({key for key,row in CASES.items() if row[0]==topic},{'ios_picker','linux_picker'})
        with patch('shutil.which',side_effect=AssertionError('unexpected tool probe')):
            default=choose(rows,{})
        self.assertEqual(default['batches'][0]['cases'],2)
        for platform,tool in [('linux','xcrun'),('darwin',None),('darwin','xcrun')]:
            with self.subTest(platform=platform,tool=tool),patch('sys.platform',platform),patch('shutil.which',return_value=tool):
                plan=choose(rows,{},local_ready=True)
                if platform=='darwin' and tool:
                    self.assertEqual(plan,default)
                    continue
                self.assertFalse(plan['batches'] or plan['remaining'] or plan['held'] or plan['unregistered'])
                issue,=plan['deferred_tools']
                self.assertEqual((issue['topic'],issue['case']),(topic,'ios_picker'))
                self.assertIn('xcrun',issue['reason'])
                self.assertIn('test_uikit_link',issue['reason'])

    def test_local_ready_uses_case_ownership_and_leaves_prior_gates_untouched(self):
        from unittest.mock import patch
        cases={'ios_picker':('M1-CI','unittest','picker.py'),'other':('M3-PICKER','unittest','other.py')}
        rows=[self.rows[0],dict(self.rows[0],id='M3-PICKER')]
        with patch('sys.platform','linux'):
            selected=choose(rows,{},cases=cases,local_ready=True,width=1)
            self.assertEqual(selected['deferred_tools'][0]['topic'],'M1-CI')
            self.assertEqual(selected['batches'][0]['topics'],['M3-PICKER'])
            for owners,topics in (({'M1-CI':['old']},()),({},['M3-PICKER'])):
                self.assertEqual(choose(rows,owners,cases=cases,topics=topics,local_ready=True),
                                 choose(rows,owners,cases=cases,topics=topics))
            rows[0]['ready']='dependencies'
            self.assertEqual(choose(rows,{},cases=cases,local_ready=True),choose(rows,{},cases=cases))

    def layout(self,*,width='auto',groups=4,space=None,cargo=False,owners=None,**options):
        topics=[('M0-'+str(i),size) for i,size in enumerate((23,31,23,22,2,6))]
        if cargo:topics.insert(1,('M2-SESSIONS',3))
        rows=[dict(self.rows[0],id=t,downstream=-i) for i,(t,_) in enumerate(topics)]
        cases={(t,i):(t,'python','test.py') for t,n in topics for i in range(n)}
        return choose(rows,owners or {},cases=cases,width=width,groups=groups,available_mib=space,**options)

    def test_auto_width_balances_whole_topics_without_more_groups(self):
        from frontier import CHECKOUT_MIB
        plan=self.layout(space=2*CHECKOUT_MIB)
        self.assertEqual(plan['auto_width'],dict(target=54,groups=2))
        self.assertEqual([b['cases'] for b in plan['batches']],[54,53])
        self.assertEqual(plan['batches'],self.layout(width=54)['batches'])
        self.assertEqual([b['cases'] for b in self.layout(width=100)['batches']],[101,6])
        self.assertNotIn('auto_width',self.layout(width=25))
        # A previously reserved topic can remove the need for a second tree.
        partial=self.layout(owners={'M0-0':['old']})
        self.assertEqual([b['cases'] for b in partial['batches']],[84])
        self.assertEqual(partial['reserved'],{'M0-0':['old']})

    def test_auto_width_keeps_the_largest_legal_scope_if_only_one_group_fits(self):
        from frontier import CHECKOUT_MIB
        for options in (dict(groups=1),dict(space=2*CHECKOUT_MIB-1)):
            plan=self.layout(**options)
            self.assertEqual(plan['auto_width']['target'],100)
            self.assertEqual(plan['batches'],self.layout(width=100,**options)['batches'])
            self.assertEqual(plan['batches'][0]['cases'],101)

    def test_auto_width_preserves_cargo_order_and_budget_before_balancing(self):
        from frontier import CHECKOUT_MIB,checkout_mib
        plain=CHECKOUT_MIB
        cargo=checkout_mib(['M2-SESSIONS'])
        for amount,counts in ((2*plain,[54,53,3]),(cargo+2*plain-1,[101,3,6]),(cargo+2*plain,[54,3,53])):
            with self.subTest(amount=amount):
                plan=self.layout(space=amount,cargo=True)
                self.assertEqual([b['cases'] for b in plan['batches']],counts)
                self.assertEqual(plan['batches'][counts.index(3)]['topics'],['M2-SESSIONS'])

    def test_cargo_first_only_changes_an_affordable_group_that_would_lose_its_budget(self):
        from frontier import HEADROOM_MIB
        for free in (2578,3007,3008,3172,3520,4032):
            with self.subTest(free=free):
                opts=dict(space=free-HEADROOM_MIB,cargo=True,groups=1)
                normal=self.layout(**opts)
                chosen=self.layout(**opts,cargo_first=True)
                self.assertIn('M2-SESSIONS',normal['remaining'])
                if free in (3008,3172):
                    self.assertEqual(chosen['batches'],[dict(topics=['M2-SESSIONS'],cases=3,linux=False,cargo_first=True)])
                    self.assertEqual(chosen['remaining'],['M0-'+str(i) for i in range(6)])
                else:self.assertEqual(chosen,normal)
        for opts in (dict(cargo=True),dict(space=2048),dict(space=2048,cargo=True,owners={'M2-SESSIONS':['old']}),
                     dict(space=2048,cargo=True,topics=['M0-1']),dict(space=2048,cargo=True,topics=['M2-SESSIONS'])):
            self.assertEqual(self.layout(**opts,cargo_first=True),self.layout(**opts))

    def test_cargo_first_preserves_fitting_prefix_and_both_internal_priority_orders(self):
        from frontier import checkout_mib, CHECKOUT_MIB
        ids=['M1-CI','M1-SAVE','M5-OWNERSHIP','M1-REMOUNT','M2-SESSIONS']
        rows=[dict(self.rows[0],id=t,downstream=-i) for i,t in enumerate(ids)]
        cold=checkout_mib(ids)
        plan=choose(rows,{},width=1,groups=2,available_mib=cold+CHECKOUT_MIB,cargo_first=True)
        first,second=plan['batches']
        self.assertEqual(first['topics'],ids[:1])
        self.assertNotIn('cargo_first',first)
        self.assertEqual(second['topics'],ids[2:3])
        self.assertTrue(second['cargo_first'])
        self.assertEqual(plan['remaining'],[ids[1],*ids[3:]])
        plan=choose(rows,{},width='auto',groups=1,available_mib=cold,cargo_first=True)
        self.assertEqual(plan['batches'][0]['topics'],[ids[2],ids[4]])
        self.assertEqual(plan['remaining'],[ids[0],ids[1],ids[3]])

    def test_locked_reservation_honors_a_late_pause_without_losing_the_pair(self):
        import time
        plans=self.groups()
        with self.registry.pool.transaction() as c:
            c.execute("CREATE TABLE IF NOT EXISTS flow_capacity(owner TEXT PRIMARY KEY,target,expires)")
            c.execute("INSERT INTO flow_capacity VALUES(?,?,?)", ('peer',0,time.time()+10))
        budget={}
        self.assertEqual(reserve(self.registry,self.rev,self.base,plans,capacity=budget),[])
        self.assertTrue(budget['paused'])
        self.assertFalse(budget['selected'])
        self.assertEqual(self.registry.pending(),[])
        with self.registry.pool.transaction() as c:
            c.execute("DELETE FROM flow_capacity WHERE owner='peer'")
        self.assertEqual(len(self.admit(plans)),2*len(plans))

    def test_atomic_conflict(self):
        plans=self.groups()
        self.registry.put(Plan(plans[-1][1].name,self.rev,'focus',base=self.base))
        with self.assertRaises(Halt):self.admit(plans)
        with snapshot(self.path) as c:
            self.assertFalse(occupied(c,self.rev,self.base))
            self.assertEqual(c.execute('SELECT count(*) FROM flow_edge').fetchone()[0],0)
    def test_one_success_per_revision(self):
        groups=self.groups()
        def act(_):
            try:return len(self.admit(groups))
            except Halt:return 0
        with ThreadPoolExecutor(4) as pool:self.assertEqual(sorted(pool.map(act,range(4))),[0,0,0,6])
        with snapshot(self.path) as c:
            owners=occupied(c,self.rev,self.base)
            self.assertFalse(occupied(c,'4'*40,self.base))
        self.assertEqual(set(owners),{'M1-CI','M1-SAVE','M1-SHELL'})
        self.assertFalse(choose(self.rows,owners)['batches'])
        self.assertEqual(set(self.registry.pending()),{f.name for f,r in groups})
        for f,r in groups:
            self.assertEqual(self.registry.blocked()[r.name],{f.name:'pending'})
            with self.assertRaises(Halt):self.registry.load(r.name)
    def test_altered_scope_rejected(self):
        f,r=self.groups()[0]
        for fake in (replace(r,topics=('M1-SHELL',)),replace(r,base='8'*40),replace(r,contract='1'*64)):
            with self.assertRaises(Halt):self.admit([(f,fake)])
    def test_all_topics_reserved_no_implied_credit(self):
        self.registry.put(Plan('all-cases',self.rev,base=self.base))
        with snapshot(self.path) as c:d=choose(self.rows,occupied(c,self.rev,self.base))
        self.assertEqual(d['reserved']['M1-CI'],['all-cases'])
        self.assertEqual(d['held']['M5-SIGN'],'dependencies')
        self.assertFalse(d['batches'])
    def test_digest_drift_is_fatal(self):
        self.admit(self.groups())
        with self.registry.pool.transaction() as c:c.execute("UPDATE flow_plan SET stamp='bad'")
        with snapshot(self.path) as c,self.assertRaises(Halt):occupied(c,self.rev,self.base)
    def test_two_processes_cannot_spend_the_same_capacity(self):
        from unittest.mock import patch
        from types import SimpleNamespace
        from frontier import CHECKOUT_MIB,HEADROOM_MIB,MIB
        one=SimpleNamespace(free=(HEADROOM_MIB+CHECKOUT_MIB)*MIB)
        def run(group):
            cap={}
            added=reserve(self.registry,self.rev,self.base,[group],capacity=cap)
            return len(added),cap['reserved'],cap['admitted']
        with patch('tree_paths.shutil.disk_usage',return_value=one),ThreadPoolExecutor(2) as pool:
            self.assertEqual(sorted(pool.map(run,self.groups()[:2])),[(0,1,0),(2,0,1)])
        self.assertEqual(len(self.registry.pending()),1)
        self.assertEqual(len(self.registry.blocked()),1)

    def test_resize_and_retry_without_partial_pairs(self):
        from unittest.mock import patch
        from types import SimpleNamespace
        from frontier import CHECKOUT_MIB,HEADROOM_MIB,MIB
        groups=self.groups()
        def space(n,after=0):
            available=SimpleNamespace(free=(HEADROOM_MIB+n*CHECKOUT_MIB)*MIB-1)
            cap={}
            with patch('tree_paths.shutil.disk_usage',return_value=available):
                result=reserve(self.registry,self.rev,self.base,groups[after:],capacity=cap)
            return cap['admitted'],len(result)
        self.assertEqual(space(1),(0,0))
        self.assertEqual(space(3),(2,4))
        self.assertEqual(space(3,2),(0,0))
        self.assertEqual(space(4,2),(1,2))
        self.assertEqual(len(self.registry.pending()),3)

    def test_linux_follows_registered_cases_for_both_producers(self):
        from platform_choice import linux_needed
        self.assertTrue(linux_needed(('M1-DISPLAY','M1-RUNE','M1-PAINT')))
        self.assertTrue(linux_needed(('M1-INSTALL',)))
        self.assertFalse(linux_needed(('M1-PAINT','M1-RUNE')))
        rows=[dict(self.rows[0],id='M1-DISPLAY')]
        self.assertTrue(choose(rows,{})['batches'][0]['linux'])
        self.assertFalse(choose(rows,{},linux=False)['batches'][0]['linux'])


    def test_external_delivery_and_returned_installation_consume_storage(self):
        from frontier import disk_budget
        root=self.path.parent
        p=Plan('registered-delivery',self.rev,mode='delivery',base=self.base,contract='a'*64)
        self.registry.put(p)
        task=root/'plans'/p.name
        task.mkdir(parents=True)
        (task/'npm-deps').write_text('previous installation')
        folder=root/'verified'/p.name
        with snapshot(self.path) as c:
            self.assertEqual(disk_budget(c,1,root)['reserved'],1)
            (folder/'node_modules').mkdir(parents=True)
            self.assertEqual(disk_budget(c,1,root)['reserved'],1)
            (folder/'tools/node-compat/node_modules').mkdir(parents=True)
            self.assertEqual(disk_budget(c,1,root)['reserved'],0)
