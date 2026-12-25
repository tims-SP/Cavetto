"""Run entirely on fake meters, local registries and fixed clocks."""
from contextlib import nullcontext
import json,time,tempfile,unittest,datetime as dt
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import patch,Mock
from graph import Halt
from station import Plan
from routing import AfterDelivery,Routing
import capacity,opencode_session as provider

class Meters(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.window=capacity.ProviderWindow(tmp.name)
        self.now=time.time()
    def test_only_known_limited_windows(self):
        when=dt.datetime(2026,12,24,20,30,tzinfo=dt.timezone.utc).timestamp()
        good=dict(status='rate-limited',resetsAt='2026-12-24T20:59:40.000Z')
        data=dict(rolling=good,weekly=dict(good,status='ok'),monthly=dict(good,resetsAt='n/a'),private=good)
        self.assertEqual(provider.quota_deadlines({'usage':data},when),dict(rolling=when+1780))
        for value in ['2030-12-30T09:30:00Z','2026-12-24T20:59:40','2026-12-23T21:00:12Z',None,True]:
            self.assertEqual(provider.quota_deadlines({'usage':{'rolling':dict(good,resetsAt=value)}},when),{})
        for value in ([data],None,{'usage':True},{'usage':{'weekly':'x'}},{'rolling':good}):
            self.assertEqual(provider.quota_deadlines(value,when),{})
    def test_one_meter_request_across_agents(self):
        tickets=[self.window.enter(self.now) for _ in range(25)]
        with patch.object(provider,'go_usage',return_value={'rolling':self.now+460,'weekly':self.now+860}) as ask:
            with ThreadPoolExecutor(25) as pool:
                results=list(pool.map(lambda t:provider.suspend(self.window,t,'credit'),tickets))
            self.assertEqual(ask.call_count,1)
            self.assertGreaterEqual(max(results),self.now+861)
        current=self.window.status()
        self.assertEqual((current['cause'],current['meter'],current['failures']),('429','weekly',1))
        self.assertRaises(capacity.ProviderPaused,self.window.enter,self.now+860)
        probe=self.window.enter(self.now+862)
        self.assertIsNotNone(probe[1])
        self.assertRaises(capacity.ProviderPaused,self.window.enter,self.now+863)
        self.window.success(probe,self.now+864)
        self.assertNotIn('meter',self.window.status())
        self.assertNotIn('reset_at',self.window.status())
        self.assertIsNone(self.window.extend_meter(current['epoch'],self.now+865,{'monthly':self.now+990}))
        self.assertEqual(self.window.status()['until'],0)
    def test_response_never_shortens_retry_after(self):
        ticket=self.window.enter(self.now)
        with patch.object(provider,'go_usage',return_value={'rolling':self.now+89}):
            until=provider.suspend(self.window,ticket,'429',650)
        self.assertGreaterEqual(until,self.now+650)
        self.assertEqual(provider.failure(1,'HTTP 429 billing settings'),'429')
    def test_failed_meter_read_keeps_fallback_private(self):
        for problem in [None,ValueError('internal sensitive content')]:
            tmp=tempfile.TemporaryDirectory()
            self.addCleanup(tmp.cleanup)
            w=capacity.ProviderWindow(tmp.name)
            with patch.object(provider,'go_usage',side_effect=problem,return_value=None):
                self.assertGreaterEqual(provider.suspend(w,w.enter(self.now),'credit'),self.now+900)
            self.assertNotIn('sensitive',w.record.read_text())
            self.assertEqual(w.status()['failures'],1)
    def test_locked_session_never_fetches_or_leaks(self):
        with patch.object(provider,'_key',None),patch('http.client.HTTPSConnection') as request:
            self.assertIsNone(provider.go_usage())
            request.assert_not_called()
    def test_no_probe_before_effective_limit(self):
        ticket=self.window.enter(self.now)
        self.window.limited(ticket,self.now,cause='credit')
        self.assertEqual(self.window.claim_meter(ticket,self.now),1)
        self.assertIsNone(self.window.claim_meter(ticket,self.now))
        self.assertIsNone(self.window.extend_meter(1,self.now,{'private':'BAD','monthly':False,'rolling':float('inf')}))
        self.assertIsNone(self.window.extend_meter(1,self.now+80,{'weekly':self.now+365}))
        self.assertIsNone(self.window.claim_meter((0,None),self.now+80))
    def test_status_has_no_unexpected_fields(self):
        conn=Mock()
        response=conn.getresponse.return_value
        response.status=200
        response.read.return_value=json.dumps({'usage':{'unexpected':{'status':'rate-limited'}},'private':'do not retain'}).encode()
        with patch.object(provider,'_key','DUMMY'),patch('http.client.HTTPSConnection',return_value=conn):
            self.assertEqual(provider.go_usage(),{})
            response.status=403
            self.assertIsNone(provider.go_usage())
            self.assertEqual(conn.close.call_count,2)

class Retry(unittest.TestCase):
    def setUp(self):
        self.parent=Plan('a-verify','b'*40,base='a'*40,after=('a',),topics=('M1-CI',))
        self.registry=Mock()
        self.registry.load.return_value=self.parent
        self.router=Routing(AfterDelivery(['a'],2))
        self.wait=dict(batches=[],added=[],remaining=['M1-CI'],capacity=dict(requested=2,admitted=0))
        self.partial=dict(batches=[dict(cases=10)],added=['first','r1'],remaining=['M1-CI'],capacity=dict(requested=2,admitted=1))
        self.ok=dict(batches=[dict(cases=10)],added=['second','r2'],remaining=[],capacity=dict(requested=1,admitted=1))
    def route(self,children=(),*,room=0,offline=False):
        with patch('routing.snapshot',return_value=nullcontext(None)),patch('recipes.followups',return_value=list(children)),patch('frontier.disk_budget',return_value={'admitted':room}):
            return self.router.run(self.registry,('a',),{},discover=False,local_only=offline)
    def test_partial_then_available(self):
        with patch('frontier.frontier',side_effect=[self.partial,self.ok]) as submit:
            self.assertEqual(self.route(['a-verify'])[0],('a-verify','first','r1'))
            self.assertEqual(self.route(),((),{}))
            self.assertEqual(self.route(room=1,offline=True),((),{}))
            self.assertEqual(submit.call_count,1)
            self.assertEqual(self.route(room=1),(('second','r2'),{}))
            self.assertEqual(submit.call_args.kwargs['groups'],1)
            self.assertEqual(self.route(room=1),((),{}))
            self.assertEqual(submit.call_count,2)
            self.assertFalse(self.router.after.deferred)
    def test_blocked_capacity_retry_is_bounded(self):
        with patch('frontier.frontier',return_value=self.wait) as submit:
            self.route(['a-verify'])
            for _ in range(12):self.route(room=1)
            self.assertEqual(submit.call_count,5)
            self.assertFalse(self.router.after.deferred)
            self.assertEqual(self.router.after.groups,2)
    def test_only_approved_version_reenters(self):
        with patch('frontier.frontier',return_value=self.wait) as submit:
            self.route(['a-verify'])
            self.registry.load.return_value=Plan('a-verify','e'*40,base='a'*40,after=('a',),topics=('M1-CI',))
            self.assertEqual(self.route(room=1),((),{'a-verify-frontier':'Halt'}))
            self.assertEqual(submit.call_count,1)
            self.assertFalse(self.router.after.deferred)
