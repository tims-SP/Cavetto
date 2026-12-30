from unittest.mock import patch
import threading,unittest
import test_autonomy as fixture
from graph import Action,Result,Halt
from station import Station
from routing import Routing,completion

class TestRouting(unittest.TestCase):
    setUp=fixture.AutonomyTests.setUp
    plan=fixture.AutonomyTests.plan
    build=fixture.AutonomyTests.build
    def test_expensive_route_does_not_delay_independent_work(self):
        started=threading.Event()
        waited=[]
        def action(ctx):
            started.set()
            return Result({'ok':True})
        self.actions['run']=Action(action)
        router=Routing()
        class Blocked(Routing):
            def run(self,*args,**kwargs):
                waited.append(started.wait(2))
                return (),{}
        self.reg.put(self.plan('fast'))
        station=Station(self.reg,self.build)
        station.attach('fast')
        result=station.run(['fast'],router=Blocked())
        self.assertTrue(result['finished'])
        self.assertTrue(waited and all(waited))
        self.assertLess(len(waited),5)
    def test_new_work_after_last_claim_still_runs(self):
        self.reg.put(self.plan('a'))
        class Continue(Routing):
            def run(r,reg,*args,**kwargs):
                with reg.pool.transaction() as c:
                    if not c.execute("SELECT 1 FROM job WHERE id='a:work' AND state='done'").fetchone():return (),{}
                    reg.insert(c,self.plan('b','a'))
                return ('b',),{}
        result=Station(self.reg,self.build).run(['a'],router=Continue())
        self.assertTrue(result['finished'])
        self.assertEqual(self.built,['a','b'])
    def test_single_failed_advisory_isolated(self):
        def split(_reg,names,waiting,**kw):
            if 'one' in waiting:raise Halt('sensitive payload')
            return ('two-local',)
        with patch('recipes.followups',return_value=['child']),patch('partial_review.split',side_effect=split):
            kwargs=dict(discover=True,local_only=False)
            reasons={name:{'field':'incomplete'} for name in ['one','two']}
            route=Routing()
            children,errors=route.run(self.reg,(),reasons,**kwargs)
            self.assertEqual(children,('child','two-local'))
            self.assertEqual(errors,{'one-local':'Halt'})
            self.assertEqual(route.run(self.reg,(),reasons,**kwargs),(('child',),{}))

    def test_transient_observation_io_retries_only_the_affected_pair(self):
        calls=[]
        def split(_reg,names,waiting,**kw):
            name=next(iter(waiting))
            calls.append(name)
            if name=='broken' or (name=='early' and calls.count(name)==1):
                raise OSError('private detail')
            return (name+'-local',)
        reasons={name:{'field':'incomplete'} for name in ('early','stable','broken')}
        route=Routing()
        with patch('recipes.followups',return_value=[]),patch('partial_review.split',side_effect=split):
            result=route.run(self.reg,(),reasons,discover=True,local_only=False)
            self.assertEqual(result,(('early-local','stable-local'),{'broken-local':'OSError'}))
            self.assertEqual(route.run(self.reg,(),reasons,discover=True,local_only=False),((),{}))
        self.assertCountEqual(calls,['early','early','stable','broken','broken'])

    def test_ready_checkouts_precede_speculative_warmup(self):
        # Both preparation threads must be usable by the two runnable fields.
        # Hold warmups until the first real checkout has run, with a bounded wait.
        loaded=threading.Event()
        order=[]
        def load(p):
            order.append(p.name)
            loaded.set()
            return self.build(p)
        def ahead(_reg,names,attached,blocked,attempted,**kwargs):
            return [(n,'parent') for n in ('warm-one','warm-two') if n not in attempted]
        def warm(registry,name,parent):
            order.append(name)
            loaded.wait(1)
            return 'deferred'
        for name in ('job-a','job-b'):
            self.reg.put(self.plan(name))
        with patch('station.build',load),patch('model_session.provider.locked',return_value=False),\
             patch('prepare_ahead.select',side_effect=ahead),patch('prepare_ahead.prepare',side_effect=warm):
            result=Station(self.reg,load).run(['job-a','job-b'])
        self.assertTrue(result['finished'],result)
        self.assertCountEqual(order[:2],['job-a','job-b'])
        self.assertCountEqual(order[2:],['warm-one','warm-two'])

    def test_global_hold_does_not_fail_named_branch(self):
        self.reg.put(self.plan('old'))
        self.reg.put(self.plan('held','old'))
        self.reg.put(self.plan('fresh'))
        flow,_=self.build(self.plan('old'))
        flow.pause()
        result=Station(self.reg,self.build).run(['fresh'],discover=True)
        self.assertFalse(result['finished'])
        self.assertTrue(result['requested_finished'])
        self.assertEqual(result['requested_waiting'],{})
        self.assertEqual(result['background_waiting'],{'held':{'old':'paused'}})
    def test_missing_or_unverified_named_success_fails_safe(self):
        stage=dict(stage='done',counts={'done':1})
        for out,errs in [({},{}),({'a':stage},{'a-verify':'Halt'}),({'a':dict(stage,summary={'passed':False})},{}),({'a':stage},{'*routing':'Error'})]:
            self.assertFalse(completion(out,errs,{},['a'],False)['requested_finished'])
        self.assertIsNone(completion({}, {}, {},[],False)['requested_finished'])
