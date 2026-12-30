"""Operational regression cases. Synthetic jobs never read production state."""
from concurrent.futures import ThreadPoolExecutor
from dataclasses import replace
from pathlib import Path
from tempfile import TemporaryDirectory
import threading,time,subprocess as sp,unittest,json
from unittest.mock import patch
from graph import Action,Flow,Spec,Result,Halt,requirements
from station import Registry,Station,Plan,publish_and_reschedule
from ledger import snapshot
from capacity import ProviderWindow
from rescue import promote

class AutonomyTests(unittest.TestCase):
    def setUp(self):
        tmp=TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        self.db=self.root/'db'
        self.reg=Registry(self.db)
        self.window=ProviderWindow(self.root)
        self.built=[]
        self.actions={'run':Action(lambda _:Result({'ok':True}))}

    def plan(self,name,*after):
        return Plan(name,'e'*40,base='a'*40,after=after)

    def build(self,p,key='run',attempts=1):
        self.built.append(p.name)
        f=Flow(self.db,p.name,p.revision,p.base,self.actions,window=self.window)
        f.add([Spec('work',key,attempts=attempts)])
        return f,None

    def test_independent_runs_start_while_checkout_slow(self):
        fast=threading.Event()
        def build(p):
            if p.name=='delay':
                if not fast.wait(3):raise ValueError('checkout blocked claims')
            return self.build(p)
        def work(ctx):
            fast.set()
            return Result({})
        self.actions['run']=Action(work)
        for k in ['delay','early']:self.reg.put(self.plan(k))
        outcome=Station(self.reg,build).run(discover=True)
        self.assertTrue(outcome['finished'],outcome)
        self.assertEqual(self.built,['early','delay'])

    def test_exporter_never_delays_claim(self):
        started=threading.Event()
        def work(ctx):
            started.set()
            return Result({})
        observed=[]
        def report():observed.append(started.wait(3))
        self.actions['run']=Action(work)
        self.reg.put(self.plan('fast'))
        station=Station(self.reg,self.build)
        station.attach('fast')
        self.assertTrue(station.run(publish=report)['finished'])
        self.assertTrue(observed and all(observed))

    def test_slow_export_coalesces_intermediate_events_and_flushes_final_state(self):
        self.reg.put(self.plan('view'))
        station=Station(self.reg,self.build)
        station.attach('view')
        states=[]
        def publish():
            with snapshot(self.db) as c:
                states.append(c.execute("SELECT state FROM job").fetchone()[0])
        with patch('station.monotonic',return_value=1),patch(
                'station.publish_and_reschedule',side_effect=lambda fn: (11,fn())):
            result=station.run(publish=publish)
        self.assertTrue(result['finished'])
        self.assertEqual(len(states),2)
        self.assertEqual(states[-1],'done')

    def test_export_delay_scales_with_cost_and_is_bounded(self):
        def unavailable():
            raise OSError('private path')
        for cost,delay in ((0,0),(.25,1),(12,10)):
            for publish,error in ((lambda: None,None),(unavailable,'OSError')):
                with patch('station.monotonic',side_effect=[80,80+cost]):
                    self.assertEqual(publish_and_reschedule(publish),(80+cost+delay,error))

    def test_durable_fan_in_and_no_duplicate_preparation(self):
        a,b,c,d=[self.plan('a'),self.plan('b','a'),self.plan('c','a'),self.plan('d','c','b','c')]
        for p in [a,b,c,d]:self.reg.put(p)
        self.assertEqual(self.reg.pending(),['a'])
        self.assertRaises(Halt,self.reg.load,'b')
        self.assertRaises(Halt,self.reg.put,self.plan('d','c'))
        self.assertTrue(Station(Registry(self.db),self.build).run(discover=True)['finished'])
        self.assertEqual(self.built[0],'a')
        self.assertEqual(set(self.built[1:3]),{'b','c'})
        self.assertEqual(self.built[3:],['d'])
        self.assertEqual(self.reg.blocked(),{})
        self.assertEqual(self.reg.pending(),[])

    def test_named_batch_recovers_its_diamond_only(self):
        for p in (self.plan('a'),self.plan('b','a'),self.plan('c','a'),
                  self.plan('d','c','b'),self.plan('e'),self.plan('f','e')):
            self.reg.put(p)
        with patch('station.requirements',wraps=requirements) as gates:
            out=Station(self.reg,self.build).run(['d'])
        self.assertTrue(out['finished'],out)
        self.assertEqual({call.args[1] for call in gates.call_args_list},{'a','b','c','d'})
        self.assertEqual(self.built[0],'a')
        self.assertEqual(sorted(self.built[1:3]),['b','c'])
        self.assertEqual(self.built[3:],['d'])
        self.assertEqual(self.reg.pending(),['e'])

    def test_named_prerequisites_only_inspect_their_ancestors(self):
        # Equal timestamps must still give discovery and named recovery
        # the same admission order even when a name index sorts a before z.
        z,a,other=self.plan('z'),self.plan('a'),self.plan('other')
        advisor=replace(self.plan('advice'),mode='focus')
        for plan in (z,other,a,advisor,self.plan('join','a','z','advice'),
                     self.plan('leaf','join'),self.plan('unrelated','other')):
            self.reg.put(plan)
        with self.reg.pool.transaction() as c:
            c.execute('UPDATE flow_plan SET created=1')

        def check():
            blocked=self.reg.blocked()
            self.assertEqual(self.reg.pending(),['z','other','a','advice'])
            for local,expected in ((True,['z','a']),(False,['z','a','advice'])):
                with patch('station.requirements',wraps=requirements) as gates:
                    ready=self.reg.prerequisites(['leaf'],blocked,local_only=local)
                self.assertEqual(ready,expected)
                self.assertEqual([call.args[1] for call in gates.call_args_list],expected+['join'])
        check()  # Registry only, no flow_run table.
        for plan in (other,a,z):
            self.build(plan)
        check()  # Started fields alongside a declared, unstarted parent.
        self.assertEqual(self.reg.prerequisites(['z'],self.reg.blocked()),[])

    def test_explicit_resume_never_wakes_suspended_prerequisites(self):
        for state in ['paused','stale']:
            p=self.plan('held-'+state)
            self.reg.put(p)
            name='consumer-'+state
            self.reg.put(self.plan(name,p.name))
            job,_=self.build(p)
            if state=='paused':job.pause()
            else:job.supersede()
            before=list(self.built)
            out=Station(self.reg,self.build).run([name],resume=True)
            self.assertFalse(out['finished'])
            self.assertEqual(self.built,before)
            self.assertEqual(out['waiting'][name],{p.name:state})

    def test_no_gate_bypass_on_failed_or_partial_aggregate(self):
        self.actions['aggregate']=Action(lambda _:Result({'failed':[],'skipped':['windows'],'counts':{'skipped':1}}))
        p=self.plan('platform')
        self.reg.put(p)
        self.reg.put(self.plan('down','platform'))
        f,_=self.build(p,'aggregate')
        f.run()
        self.assertEqual(self.reg.blocked(),{'down':{'platform':'incomplete'}})
        self.reg.put(self.plan('another','platform'))
        self.reg.put(self.plan('other','platform'))
        # The router schedules local reviews in gate order, independent of
        # the order in which overlapping dependencies were visited.
        for names in (['another','down'],['down','another']):
            self.assertEqual(list(self.reg.blocked(names).items()),
                             [(key,{'platform':'incomplete'}) for key in ('another','down')])
        self.assertEqual(self.reg.pending(),[])
        result=Station(self.reg,self.build).run(discover=True)
        self.assertFalse(result['finished'])
        self.assertRaises(Halt,Station(self.reg,self.build).attach,'down')
        self.assertEqual(self.built,['platform'])

    def test_refuse_unknown_cycle_and_different_parent(self):
        self.assertRaises(ValueError,self.reg.put,self.plan('bad','bad'))
        self.assertRaises(Halt,self.reg.put,self.plan('a','future'))
        self.reg.put(self.plan('b'))
        self.assertRaises(Halt,self.reg.put,replace(self.plan('moved','b'),revision='f'*40))
        self.assertRaises(Halt,self.reg.put,replace(self.plan('rebased','b'),base='f'*40))
        self.assertEqual(self.reg.pending(),['b'])

    def test_exact_handoff_revision_can_unlock_tests(self):
        self.actions['handoff']=Action(lambda _:Result({'local':'f'*40,'merge':False}))
        f,_=self.build(self.plan('release'),'handoff')
        f.run()
        self.assertRaises(Halt,self.reg.put,replace(self.plan('other','release'),revision='b'*40))
        self.reg.put(replace(self.plan('new','release'),revision='f'*40))
        self.assertTrue(Station(self.reg,self.build).run(discover=True)['finished'])

    def test_deny_parent_superseded_after_preparation(self):
        a=self.plan('a');self.reg.put(a)
        f,_=self.build(a);f.run()
        b=self.plan('b','a');self.reg.put(b)
        g,_=self.build(b)
        f.supersede()
        self.assertIsNone(g.claim())
        self.assertEqual(self.reg.blocked(),{'b':{'a':'stale'}})

    def test_db_edited_edges_rejected(self):
        self.reg.put(self.plan('a'))
        self.reg.put(self.plan('b','a'))
        with self.reg.pool.transaction() as c:c.execute("DELETE FROM flow_edge")
        self.assertRaises(Halt,self.reg.load,'b')

    def test_validation_failure_cannot_spend_recovery_budget(self):
        def reject(ctx):raise RuntimeError('detail must not be preserved')
        self.actions['review']=Action(reject,remote=True)
        f,_=self.build(self.plan('shape'),'review')
        f.run()
        self.assertFalse(promote(f))
        with snapshot(self.db) as c:
            row=c.execute('SELECT result,attempt FROM job').fetchone()
            self.assertEqual(row['attempt'],1)
            self.assertNotIn('preserved',row['result'])

    def test_new_batch_arriving_while_another_runs(self):
        self.reg.put(self.plan('first'))
        def start(ctx):
            self.reg.put(self.plan('arrived','first'))
            return Result({'arrived':True})
        self.actions['start']=Action(start)
        def build(p):return self.build(p,'start' if p.name=='first' else 'run')
        outcome=Station(self.reg,build).run(discover=True)
        self.assertTrue(outcome['finished'])
        self.assertEqual(self.built,['first','arrived'])

if __name__=='__main__':unittest.main()
