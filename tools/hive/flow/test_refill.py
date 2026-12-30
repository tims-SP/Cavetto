import sqlite3,tempfile,unittest
from types import SimpleNamespace
from pathlib import Path
from unittest.mock import patch,Mock
from graph import Halt
from refill import demand,Pipeline,LIMIT

REV='c'*40
def group(tag='a',remaining=1):
    return dict(revision=REV,added=['field-'+tag,'assess-'+tag],batches=[dict(cases=19)],remaining=['later']*remaining)

class RefillTests(unittest.TestCase):
    def test_proposal_pipeline_tracks_development_and_independent_review(self):
        from refill import progress_sources
        selection = dict(fields=['a'], pending_reviews=['b'], proposals={'name':'draft'}, triage={'name':'c'})
        self.assertEqual(set(progress_sources(selection)), {'a','b','draft','c'})

    def setUp(self):
        d=tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.reg=SimpleNamespace(db=Path(d.name)/'queue')
        self.c=c=sqlite3.connect(self.reg.db,isolation_level=None)
        self.addCleanup(c.close)
        c.executescript("""
            CREATE TABLE flow_run(name,state,revision);
            CREATE TABLE flow_node(run,id);
            CREATE TABLE job(id,role,state);
            CREATE TABLE flow_plan(name,spec);
        """)
        c.execute("INSERT INTO flow_run VALUES('field-a','open',?)",(REV,))
        for i in range(30):
            c.execute("INSERT INTO flow_node VALUES ('field-a',?)",(i,))
            c.execute("INSERT INTO job VALUES (?,'measure','ready')",(i,))
        self.parent=Mock(after=None)
        self.parent.run.side_effect=lambda *a,**k:(('parallel',),{})
        self.pipeline=Pipeline(self.parent,1,19,['M1-CI'],group())
        def fixture(name,**kw):
            p=patch(name,**kw)
            self.addCleanup(p.stop)
            return p.start()
        self.budget=fixture('refill.disk_budget',return_value={'admitted':1})
        self.head=fixture('refill.git',side_effect=lambda repo,arg,*a:REV if arg=='rev-parse' else '')
        self.frontier=fixture('refill.frontier',return_value=group('b'))
    def tick(self,*names,local=False,blocked=None):
        return self.pipeline.run(self.reg,names,blocked or {},discover=False,local_only=local)
    def finish(self,n=15):
        self.c.execute("UPDATE job SET state='done' WHERE id<?",(n,))
    def test_advance_before_tail_exactly_once(self):
        self.finish(14)
        self.tick('field-a')
        self.frontier.assert_not_called()
        self.finish()
        self.assertEqual(self.tick('field-a'),(('parallel','field-b','assess-b'),{}))
        self.tick('field-a','field-b')
        self.frontier.assert_called_once_with(revision=REV,apply=True,width=19,topics=('M1-CI',),groups=1,workers=None)
    def test_refill_preserves_requested_worker_count(self):
        self.pipeline=Pipeline(self.parent,1,19,['M1-CI'],group(),workers=LIMIT)
        self.finish()
        self.tick('field-a')
        self.assertEqual(self.frontier.call_args.kwargs['workers'],LIMIT)
    def test_full_backlog_and_low_disk_defer(self):
        self.finish()
        self.c.execute("UPDATE job SET role='assess',state='ready'")
        self.c.execute("INSERT INTO flow_node VALUES('field-a',40)")
        self.c.execute("INSERT INTO job VALUES(40,'measure','done')")
        for i in range(LIMIT*2):
            self.c.execute("INSERT INTO flow_node VALUES('field-a',?)",(50+i,))
            self.c.execute("INSERT INTO job VALUES(?,'design','running')",(50+i,))
        self.assertEqual(demand(self.c,REV,'field-a'),'enough')
        self.c.execute("UPDATE job SET state='done'")
        self.budget.return_value={'admitted':0}
        self.tick('field-a')
        self.frontier.assert_not_called()
        self.budget.return_value={'admitted':1}
        self.tick('field-a')
        self.assertEqual(self.frontier.call_count,1)
    def test_automatic_refill_tracks_the_live_budget_instead_of_a_fixed_backlog(self):
        import time
        from capacity import TTL
        self.auto()
        self.budget.return_value={'admitted':1,'free_mib':8000}
        self.finish(30)
        self.c.execute('CREATE TABLE flow_capacity(owner PRIMARY KEY,target,expires)')
        self.c.execute("INSERT INTO flow_run VALUES('assess-a','open',?)",(REV,))
        for i in range(50):
            self.c.execute("INSERT INTO flow_node VALUES('assess-a',?)",(50+i,))
            self.c.execute("INSERT INTO job VALUES(?,'assess','ready')",(50+i,))
        def automatic():
            return demand(self.c,REV,'field-a',automatic=True)
        def vote(owner,limit,expires):
            self.c.execute('INSERT OR REPLACE INTO flow_capacity VALUES(?,?,?)',(owner,limit,expires))
        now=time.time()
        with patch('refill.time.time',return_value=now):
            self.assertEqual(automatic(),'enough')
            attached=['field-a','assess-a']
            before=self.pipeline.stamp(self.reg,attached,{})
            vote('first',2*LIMIT,now+TTL)
            self.assertEqual(automatic(),'admit')
            self.assertEqual(demand(self.c,REV,'field-a'),'enough')
            self.assertNotEqual(self.pipeline.stamp(self.reg,attached,{}),before)
            vote('peer',8,now+TTL)
            self.c.execute("UPDATE job SET state='done' WHERE id>=66")
            self.assertEqual(automatic(),'enough')
            self.assertEqual(demand(self.c,REV,'field-a'),'admit')
            vote('peer',8,now)
            self.assertEqual(automatic(),'admit')
            self.c.execute("UPDATE job SET state='ready' WHERE id>=66")
            vote('first',2*LIMIT,now)
            self.assertEqual(automatic(),'enough')

    def test_zero_budget_defers_next_automatic_checkout_even_when_the_queue_is_empty(self):
        import time
        from capacity import TTL
        choose=self.auto()
        self.finish(30)
        self.c.execute('CREATE TABLE flow_capacity(owner PRIMARY KEY,target,expires)')
        self.c.execute('INSERT INTO flow_capacity VALUES(?,?,?)', ('peer', 0, time.time()+TTL))
        self.assertEqual(demand(self.c,REV,'field-a',automatic=True),'hold')
        self.tick('field-a')
        choose.assert_not_called()
        self.c.execute("UPDATE flow_capacity SET target=1")
        self.assertEqual(demand(self.c,REV,'field-a',automatic=True),'admit')

    def test_late_pause_keeps_the_refill_budget_and_does_not_report_full_disk(self):
        choose=self.auto()
        self.finish(30)
        choose.return_value=dict(group(),fields=[],pending_reviews=[],names=[],added=[],batches=[],
                                 capacity=dict(paused=True,admitted=0))
        self.tick('field-a')
        self.assertEqual((self.pipeline.status,self.pipeline.remaining),('hold',1))
        self.assertIsNone(self.pipeline.deferred)
        choose.return_value=dict(group('b'),fields=['field-b'],pending_reviews=[],
                                 names=['field-b','assess-b'])
        self.tick('field-a')
        self.assertEqual(self.pipeline.remaining,0)

    def test_primary_does_not_inherit_from_unrelated_sources(self):
        self.finish()
        self.tick('unrelated')
        self.tick('field-a',local=True)
        self.tick('field-a',blocked={'field-a':{'other':'pending'}})
        self.c.execute("UPDATE flow_run SET state='paused'")
        self.tick('field-a')
        self.frontier.assert_not_called()
    def test_followup_checks_actual_revision(self):
        self.finish()
        self.parent.after=SimpleNamespace(reports=[group()])
        self.pipeline=Pipeline(self.parent,2,25,[])
        self.head.side_effect=None
        self.head.return_value='f'*40
        self.tick('field-a')
        self.frontier.assert_not_called()
        self.assertEqual(self.pipeline.status,'moved')
    def test_race_cannot_repeat_or_block_existing_children(self):
        self.finish()
        self.frontier.side_effect=Halt('another coordinator')
        self.assertEqual(self.tick('field-a'),(('parallel',),{'*refill':'Halt'}))
        self.tick('field-a')
        self.frontier.assert_called_once()
    def test_coverage_and_bounds(self):
        self.assertEqual(Pipeline(self.parent,1,25,[],group('a',0)).status,'covered')
        for n in (True,0,4):
            with self.assertRaises(ValueError):Pipeline(self.parent,n,25,[])
        with self.assertRaises(Halt):Pipeline(self.parent,1,25,[],dict(group(),added=['field-a','assess-z']))

    def auto(self, *, groups=1, **overrides):
        plan=dict(group(), fields=['field-a'], pending_reviews=[], names=['field-a','assess-a'])
        plan.update(overrides)
        self.pipeline=Pipeline(self.parent,groups,19,['M1-CI'],plan,workers=LIMIT,
                               automatic=True,triage=True,propose=True)
        return self.enterContext(patch('refill.autonomous'))

    def test_auto_budget_counts_resumed_pairs_and_reviews_even_without_new_plans(self):
        choose=self.auto(groups=2,added=[])
        choose.side_effect=[
            dict(group('b'),added=[],fields=['field-b'],pending_reviews=[],names=['field-b','assess-b']),
            dict(group('c'),added=[],fields=[],pending_reviews=['assess-c'],names=['assess-c'],batches=[])]
        self.finish(14)
        self.tick('field-a','assess-a')
        choose.assert_not_called()
        self.finish()
        names=('field-a','assess-a')
        self.assertEqual(self.tick(*names),(('parallel','field-b','assess-b'),{}))
        choose.assert_called_once_with(revision=REV,apply=True,width=19,topics=('M1-CI',),groups=1,
            workers=LIMIT,attached=frozenset((*names,'parallel')),triage=True,propose=True)
        self.assertEqual(self.pipeline.remaining,1)
        names+=('field-b','assess-b')
        self.tick(*names)
        self.assertEqual(choose.call_count,1)
        self.c.execute("UPDATE flow_run SET name='field-b'")
        self.c.execute("UPDATE flow_node SET run='field-b'")
        self.assertEqual(self.tick(*names),(('parallel','assess-c'),{}))
        self.tick(*names,'assess-c')
        self.assertEqual(choose.call_count,2)
        self.assertEqual(self.pipeline.remaining,0)
        self.assertEqual(self.pipeline.reports[-1]['names'],['assess-c'])
        self.frontier.assert_not_called()

    def test_auto_review_only_and_observer_only_have_a_progress_trigger(self):
        for role,name,options in (
            ('assess','assess-due',dict(pending_reviews=['assess-due'])),
            ('assess','assess-split-local',dict(pending_reviews=['assess-split'],
                                               advisory={'assess-split':dict(name='assess-split-local')})),
            ('assign','triage-source',dict(triage={'name':'triage-source'})),
            ('develop','proposals-first',dict(proposals={'name':'proposals-first'})),
            ('review','proposals-second',dict(proposals={'name':'proposals-second'}))):
            with self.subTest(role=role,name=name):
                choose=self.auto(fields=[],remaining=[],added=[],names=[name],**options)
                choose.return_value=dict(group('b'),added=[],fields=[],pending_reviews=[],
                                         names=['triage-other'],batches=[],triage=dict(name='triage-other'))
                self.c.execute("UPDATE flow_run SET name=?",(name,))
                self.c.execute("UPDATE flow_node SET run=?",(name,))
                self.c.execute("UPDATE job SET role=?,state='ready'",(role,))
                self.tick(name)
                choose.assert_not_called()
                self.finish()
                self.assertEqual(self.tick(name),(('parallel','triage-other'),{}))

    def test_auto_first_productive_group_can_trigger_otherwise_independent_refill(self):
        choose=self.auto(fields=['field-inflight','field-a'])
        choose.return_value=dict(group('b'),fields=['field-b'],pending_reviews=[],names=['field-b','assess-b'])
        self.finish()
        self.tick('field-inflight','field-a',local=True)
        self.tick('field-inflight','field-a',blocked={'field-a':{'previous':'incomplete'}})
        self.c.execute("UPDATE flow_run SET state='paused'")
        self.tick('field-inflight','field-a')
        choose.assert_not_called()
        self.c.execute("UPDATE flow_run SET state='open'")
        self.tick('field-inflight','field-a')
        self.assertEqual(choose.call_count,1)

    def test_auto_deferred_selection_does_not_spend_allowance_or_reopen_covered_work(self):
        choose=self.auto()
        choose.return_value=dict(group(),added=[],fields=[],pending_reviews=[],names=[],batches=[])
        self.finish()
        self.tick('field-a')
        self.assertEqual((self.pipeline.remaining,self.pipeline.status),(1,'storage'))
        choose.return_value.update(remaining=[])
        self.tick('field-a')
        self.assertEqual((self.pipeline.remaining,self.pipeline.status),(0,'covered'))
        self.tick('field-a')
        self.assertEqual(choose.call_count,2)

    def test_proposals_wait_for_source_without_spending_the_last_group(self):
        choose=self.auto()
        self.finish()
        choose.return_value=dict(group(remaining=0),added=[],fields=[],pending_reviews=[],names=[],batches=[],
                                 proposals_deferred='need an admitted or installed successful field')
        self.tick('field-a')
        self.assertEqual((self.pipeline.status,self.pipeline.remaining),('awaiting',1))
        choose.return_value=dict(group(remaining=0),added=[],fields=[],pending_reviews=[],batches=[],
                                 names=['draft'],proposals={'name':'draft'})
        self.assertEqual(self.tick('field-a'),(('parallel','draft'),{}))
        self.assertEqual((self.pipeline.status,self.pipeline.remaining),('limit',0))

    def cold_rust(self,restoring=()):
        import frontier
        topics=['M5-CATALOG','M5-REPAIR','M1-SPACES','M1-SCOPE','M2-MAPS','M5-OWNERSHIP']
        choose=self.auto()
        self.pipeline.topics=()
        self.finish()
        space=self.enterContext(patch('frontier.workspace_space',return_value=2351*frontier.MIB))
        self.budget.side_effect=frontier.disk_budget
        def select(**kwargs):
            capacity=frontier.disk_budget(self.c,1,batches=[topics],restoring=restoring)
            if capacity['admitted']:
                return dict(group('b',0),fields=['field-b'],pending_reviews=[],
                            names=['field-b','assess-b'],capacity=capacity)
            return dict(group(),added=[],fields=[],pending_reviews=[],names=[],batches=[],
                        remaining=topics,capacity=capacity)
        choose.side_effect=select
        return choose,space

    def test_auto_rechecks_rust_space_only_when_a_cold_group_can_fit(self):
        from frontier import MIB
        choose,space=self.cold_rust()
        # Ordinary progress changes the event cursor. Each of these 31
        # samples fits a plain checkout, but not the pending Cargo group.
        for i in range(31):
            space.return_value=(2351-i*10)*MIB
            self.c.execute("UPDATE job SET state=? WHERE id=29",('ready' if i%2 else 'running',))
            self.assertEqual(self.tick('field-a'),(('parallel',),{}))
        self.assertEqual(self.parent.run.call_count,31)
        self.assertEqual(choose.call_count,1)
        self.assertEqual((self.pipeline.status,self.pipeline.remaining),('storage',1))
        space.return_value=3008*MIB-1
        before=self.pipeline.stamp(self.reg,['field-a'],{})
        self.tick('field-a')
        self.assertEqual(choose.call_count,1)
        space.return_value+=1
        self.assertNotEqual(self.pipeline.stamp(self.reg,['field-a'],{}),before)
        self.assertEqual(self.tick('field-a'),(('parallel','field-b','assess-b'),{}))
        self.assertEqual([r['names'] for r in self.pipeline.reports],[[],['field-b','assess-b']])
        self.assertEqual(self.pipeline.remaining,0)

    def test_low_disk_still_routes_new_dependencies_and_local_reviews(self):
        choose,_=self.cold_rust()
        self.tick('field-a')
        self.tick('field-a')
        self.assertEqual(choose.call_count,1)
        self.c.execute("UPDATE flow_run SET state='paused'")
        self.tick('field-a')
        self.assertEqual(choose.call_count,1)
        self.c.execute("UPDATE flow_run SET state='open'")
        self.tick('field-a')
        self.assertEqual(choose.call_count,2)
        self.tick('field-a','assess-a',blocked={'assess-a':{'field-a':'pending'}})
        self.assertEqual(choose.call_count,3)
        self.tick('field-a','assess-a',blocked={'assess-a':{'field-a':'incomplete'}})
        self.assertEqual(choose.call_count,4)
        choose.side_effect=None
        choose.return_value=dict(group(),added=[],fields=[],pending_reviews=['assess-b'],batches=[],
                                 names=['assess-b'],advisory={'assess-b':{'name':'assess-b-local'}})
        self.assertEqual(self.tick('field-a','assess-a'),(('parallel','assess-b'),{}))
        self.assertEqual(self.pipeline.targets,('assess-b-local',))
        self.assertEqual(self.pipeline.remaining,0)

    def test_released_reservation_wakes_refill_at_the_same_free_space(self):
        from frontier import MIB
        choose,space=self.cold_rust()
        space.return_value=3008*MIB
        self.c.execute("""INSERT INTO flow_plan VALUES('field-restoring',
                       '{"mode":"test","topics":["M1-CI"]}')""")
        with patch('frontier.installed',return_value=False) as ready:
            self.tick('field-a')
            before=self.pipeline.stamp(self.reg,['field-a'],{})
            self.tick('field-a')
            self.assertEqual(choose.call_count,1)
            ready.return_value=True
            self.assertNotEqual(self.pipeline.stamp(self.reg,['field-a'],{}),before)
            self.assertEqual(self.tick('field-a'),(('parallel','field-b','assess-b'),{}))

    def test_cold_review_restore_is_included_in_the_rust_wakeup_threshold(self):
        from frontier import MIB
        choose,space=self.cold_rust(restoring=['field-complete'])
        names=['field-a','assess-complete']
        space.return_value=3008*MIB
        self.tick(*names)
        space.return_value=3520*MIB-1
        before=self.pipeline.stamp(self.reg,names,{})
        self.tick(*names)
        self.assertEqual(choose.call_count,1)
        space.return_value+=1
        self.assertNotEqual(self.pipeline.stamp(self.reg,names,{}),before)
        self.assertEqual(self.tick(*names),(('parallel','field-b','assess-b'),{}))

    def test_installed_source_wakes_shared_observer_despite_rust_storage_wait(self):
        for kind in ('triage','proposals'):
            with self.subTest(kind=kind),patch('refill.installed',return_value=False) as ready:
                choose,_=self.cold_rust()
                self.tick('field-a')
                before=self.pipeline.stamp(self.reg,['field-a'],{})
                self.tick('field-a')
                self.assertEqual(choose.call_count,1)
                ready.return_value=True
                self.assertNotEqual(self.pipeline.stamp(self.reg,['field-a'],{}),before)
                choose.side_effect=None
                choose.return_value=dict(group(),added=[],fields=[],pending_reviews=[],batches=[],
                                         names=['observer'],**{kind:{'name':'observer'}})
                self.assertEqual(self.tick('field-a'),(('parallel','observer'),{}))
                self.assertEqual(self.pipeline.remaining,0)

    def test_candidate_change_during_storage_wait_stops_admission(self):
        choose,_=self.cold_rust()
        self.tick('field-a')
        self.head.side_effect=lambda repo,arg,*a:'e'*40 if arg=='rev-parse' else ''
        self.assertEqual(self.tick('field-a'),(('parallel',),{}))
        self.assertEqual((self.pipeline.status,self.pipeline.remaining),('moved',0))
        self.assertEqual(choose.call_count,1)

    def test_auto_stops_on_changed_head_or_duplicate_without_losing_router_children(self):
        choose=self.auto()
        choose.return_value=dict(group(),fields=['field-a'],pending_reviews=[],names=['field-a','assess-a'])
        self.finish()
        self.assertEqual(self.tick('field-a'),(('parallel',),{'*refill':'Halt'}))
        self.assertEqual(self.pipeline.remaining,0)
        self.auto()
        self.head.side_effect=lambda repo,arg,*a:REV if arg=='rev-parse' else ' M changed'
        self.assertEqual(self.tick('field-a'),(('parallel',),{}))
        self.assertEqual(self.pipeline.status,'moved')
        self.assertEqual(self.pipeline.remaining,0)
