import unittest, tempfile, time, json, pathlib, subprocess as sp, sqlite3, threading
from unittest.mock import patch
from concurrent.futures import ThreadPoolExecutor
from graph import Action, Spec, Result, Flow, Halt
import agents, engine, capacity
from rescue import promote

class RecoveryTest(unittest.TestCase):
    def setUp(self):
        d=tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.root=pathlib.Path(d.name)
        self.window=capacity.ProviderWindow(self.root)
        p=patch.object(capacity,'WINDOW',self.window)
        p.start(); self.addCleanup(p.stop)
    def pool(self,actions,label='rescue',**kw):
        return Flow(self.root/'db',label,'c'*40,'d'*40,actions,window=self.window,**kw)

    def test_probe_requires_the_boolean_true_not_numeric_equivalents(self):
        for i, value in enumerate(('1', '1.0', 'true, "ready": true', 'true, "extra": 1', '"true"')):
            with self.subTest(value=value):
                window = capacity.ProviderWindow(self.root / f'probe-{i}')
                now = time.time()
                window.limited(window.enter(now), now, cause='authentication')
                with patch.object(capacity, 'WINDOW', window), patch.object(
                    engine, 'run', return_value=(0, '{"ready":' + value + '}', '')
                ), self.assertRaises(capacity.ProviderPaused):
                    engine.probe_provider(login_probe=True)
                self.assertGreater(window.status()['failures'], 0)
                self.assertIsNone(window.status()['probe'])

    def test_timeout_cluster_is_committed_in_one_window_transaction(self):
        ticket = self.window.enter(100)
        self.assertIsNone(self.window.timeout(ticket, 101))
        with patch.object(self.window, '_locked', wraps=self.window._locked) as lock:
            self.assertEqual(self.window.timeout(ticket, 102), 162)
            self.assertEqual(lock.call_count, 1)
        self.window.success(ticket, 103)
        with self.assertRaises(capacity.ProviderPaused):
            self.window.enter(104)
    def test_outage_opens_one_gate_no_diagnostics_persist(self):
        with patch.object(engine,'run',return_value=(1,'','API connection failed while sending request PRIVATE')) as call:
            for i in range(10):
                with self.assertRaises(capacity.ProviderPaused) as failure:
                    engine.provider_call(self.root,'tiny',self.root/'example.json','review')
                self.assertEqual(failure.exception.cause,'network')
            self.assertEqual(call.call_count,1)
        self.assertEqual(self.window.status()['failures'],1)
        self.assertFalse(any(b'PRIVATE' in f.read_bytes() for f in self.root.glob('*') if f.is_file()))
    def test_single_timeout_does_not_suppress_unrelated_tasks_burst_does(self):
        fail=sp.TimeoutExpired('unused',10)
        with patch.object(engine,'run',side_effect=fail) as launch:
            with self.assertRaises(sp.TimeoutExpired):engine.provider_call(self.root,'one',self.root/'one.json','review')
            self.assertEqual(self.window.status()['failures'],0)
            with self.assertRaises(capacity.ProviderPaused) as failure:engine.provider_call(self.root,'two',self.root/'two.json','review')
            self.assertTrue(failure.exception.job_timeout)
            self.assertEqual(launch.call_count,2)
        self.assertTrue(self.window.status()['until']>time.time())
    def test_recent_success_does_not_confuse_slow_reviews_with_outage(self):
        ticket=self.window.enter(1)
        self.window.success(ticket,100)
        for t in (101,105,110,115):self.assertIsNone(self.window.timeout(ticket,t))
        self.assertEqual(self.window.timeout(ticket,116),176)
        self.window.success(ticket,117)
        self.assertRaises(capacity.ProviderPaused,self.window.enter,118)
        probe=self.window.enter(176)
        self.assertEqual(self.window.timeout(probe,177),297)

    def test_explicit_retry_after_overrides_an_active_stream(self):
        ticket=self.window.enter(1)
        self.window.success(ticket,10)
        self.assertEqual(self.window.limited(ticket,12,180),192)
        self.assertRaises(capacity.ProviderPaused,self.window.enter,13)
        self.assertEqual(self.window.status()['cause'],'429')

    def test_provider_failure_is_not_a_transport_signal(self):
        with patch.object(engine,'run',return_value=(1,'','bad input 400 PRIVATE')):
            with self.assertRaises(RuntimeError) as failure:
                engine.provider_call(self.root,'tiny',self.root/'example.json','review')
        self.assertNotIsInstance(failure.exception,capacity.ProviderPaused)
        self.assertEqual(self.window.status()['failures'],0)
    def test_defer_during_probe_rechecks_shared_window_after_success(self):
        p=self.pool({'net':Action(lambda ctx:Result({}),True)})
        p.add([Spec('main','net')])
        ticket=self.window.enter(1)
        t=self.window.limited(ticket,time.time()-100)
        probe=self.window.enter(time.time())
        self.assertIsNone(p.claim())
        self.window.success(probe)
        claim=p.claim()
        self.assertIsNotNone(claim)
        p.defer(claim,capacity.ProviderPaused(time.time()+478,shared=True))
        self.assertIsNotNone(p.claim())
    def test_recover_only_unresolved_leaves_and_join(self):
        calls=[]
        def work(ctx):
            calls.append(ctx.name)
            if ctx.name.endswith('/leaf') and ctx.attempt==1:raise sp.TimeoutExpired('unused',12)
            if ctx.name=='root':return Result({'plan':1},[Spec('leaf','leaf',attempts=1),Spec('other','leaf')])
            if ctx.name=='deny':raise Halt('contract change')
            return Result({'n':ctx.attempt})
        p=self.pool({'leaf':Action(work,True),'root':Action(work,True,children=('leaf',))})
        p.add([Spec('root','root'),Spec('join','leaf',after=('root',)),Spec('deny','leaf')])
        original=p.run()
        self.assertEqual(original['join'],'blocked')
        self.assertEqual(promote(p),['root/leaf'])
        self.assertEqual(p.run(),{'root':'done','root/leaf':'done','root/other':'done','deny':'blocked','join':'done'})
        self.assertEqual(calls.count('root'),1)
        self.assertEqual(calls.count('root/other'),1)
        self.assertEqual(calls.count('root/leaf'),2)
        self.assertFalse(promote(p))
    def test_retry_uses_persisted_budget_and_no_unsafe_retry(self):
        def fail(ctx):raise sp.TimeoutExpired('test',15)
        p=self.pool({'net':Action(fail,True),'write':Action(fail)})
        p.add([Spec('fetch','net',attempts=1),Spec('commit','write',attempts=1)])
        p.run()
        self.assertEqual(promote(p),['fetch'])
        claim=p.claim()
        self.assertEqual(claim[0].attempts,2)
        self.assertEqual(claim[1],2)
        p._execute(claim)
        self.assertFalse(promote(p))
    def test_stale_deferred_leases_do_not_resurrect(self):
        p=self.pool({'net':Action(lambda c:Result({}),True)})
        p.add([Spec('r','net')])
        claim=p.claim()
        p.supersede()
        p.defer(claim,capacity.ProviderPaused(12))
        self.assertEqual(p.states()['r'],'stale')

    def test_cluster_timeout_spends_budget_once_but_a_probe_never_does(self):
        flow=self.pool({'net':Action(lambda _:Result({}),True)})
        flow.add([Spec('limited','net',attempts=1)])
        held=flow.claim()
        self.assertTrue(flow.defer(held,capacity.ProviderPaused(1,'network',shared=True)))
        self.assertEqual(flow.states()['limited'],'ready')
        claim=flow.claim()
        self.assertEqual(claim[1],1)
        failure=capacity.ProviderPaused(time.time()+60,'network',shared=True,job_timeout=True)
        self.assertFalse(flow.defer(held,failure))
        self.assertTrue(flow.defer(claim,failure))
        self.assertFalse(flow.defer(claim,failure))
        self.assertEqual(flow.states()['limited'],'blocked')
        self.assertIsNone(flow.claim())

    def test_timeout_on_connectivity_probe_does_not_charge_a_pending_job(self):
        ticket=self.window.enter(time.time()-200)
        self.window.limited(ticket,time.time()-200,cause='network')
        with patch.object(engine,'run',side_effect=sp.TimeoutExpired('probe',45)) as launch:
            with self.assertRaises(capacity.ProviderPaused) as pending:
                engine.provider_call(self.root,'real work',self.root/'work.json','review')
            self.assertFalse(pending.exception.job_timeout)
            self.assertEqual(launch.call_count,1)
            self.assertEqual(launch.call_args.kwargs['timeout'],45)
        self.assertFalse((self.root/'work.json').exists())

if __name__=='__main__':unittest.main()
