"""No calls to a provider. All scheduler and lock state lives in temporary directories."""
import tempfile,unittest,time,sqlite3,json
from pathlib import Path
from unittest.mock import patch
from concurrent.futures import ThreadPoolExecutor
from graph import Flow,Fleet,Halt,Spec,Action,Result,claim_group,remote_limit
from station import Station,Registry,Plan,inspect_task,audit_proofs
from ledger import snapshot,nodes,transition,check_links,timing,report
from capacity import LIMIT,ProviderWindow

class ServiceTest(unittest.TestCase):
    def setUp(self):
        t=tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.dir=Path(t.name)
        self.db=self.dir/'jobs'
        self.reg=Registry(self.db)
        self.actions={'run':Action(lambda ctx:Result({'ok':True})),
                      'remote':Action(lambda ctx:Result({'ok':True}),True),
                      'write':Action(lambda ctx:Result({'ok':True}),resources=lambda s:('writer',))}
        self.window=ProviderWindow(self.dir)
    def plan(self,name,**kw):
        return Plan(name,'b'*40,base='a'*40,**kw)
    def flow(self,name,specs,**kw):
        p=Flow(self.db,name,'b'*40,'a'*40,self.actions,window=self.window,**kw)
        p.add(specs)
        return p
    def build(self,p):
        return self.flow(p.name,[Spec('start','run'),Spec('end','run',after=('start',))]),None
    def test_paired_timing_reports_relative_events_in_initial_order_only(self):
        self.reg.put(self.plan('private-source'))
        self.reg.put(self.plan('blocked-review',after=('private-source',)))
        clock=[184.0]
        def load(p):
            clock[0] += 1.25
            return self.build(p)
        class Controller(Station):
            def accept(self,*args,**kwargs):
                clock[0] += .125
                super().accept(*args,**kwargs)
        names=['blocked-review','private-source']
        with patch('station.monotonic',create=True,side_effect=lambda:clock[0]):
            result=Controller(self.reg,load).run(names,paired_preflight={'names':names})
        self.assertTrue(result['finished'],result)
        self.assertIn('paired_timing',result)
        self.assertEqual(result['paired_timing'],[
            dict(unblocked=1.375,warmup=None,checkout=dict(submitted=1.375,started=1.375,ended=2.625,
                                                        attached=2.75,state='attached')),
            dict(unblocked=0,warmup=None,checkout=dict(submitted=0,started=0,ended=1.25,
                                                    attached=1.375,state='attached'))])

    def test_wait_for_first_checkout_before_reading_gates_again(self):
        from concurrent.futures import wait
        from threading import Event
        self.reg.put(self.plan('single'))
        release=Event()
        before_wait=[]
        def build(p):
            if not release.wait(4):raise Halt('checkout did not get a turn')
            return self.build(p)
        def observe(*args,**kwargs):
            before_wait.append(gates.call_count)
            release.set()
            return wait(*args,**kwargs)
        with patch.object(self.reg,'blocked',wraps=self.reg.blocked) as gates,patch('station.wait',observe):
            result=Station(self.reg,build).run(['single'])
        self.assertTrue(result['finished'],result)
        self.assertEqual(before_wait[0],1)

    def test_paired_timing_separates_queue_cutoff_from_preparation(self):
        self.reg.put(self.plan('late-source'))
        expired=[]
        station=Station(self.reg,lambda p:self.fail('must not start'))
        submit=ThreadPoolExecutor.submit
        def dispatch(pool,op,*args,**kwargs):
            if args and args[0]==station.prepare:expired.append(True)
            return submit(pool,op,*args,**kwargs)
        with patch.object(ThreadPoolExecutor,'submit',dispatch),patch('station.time') as wall:
            wall.time.side_effect=lambda:time.time()+(60 if expired else 0)
            result=station.run(['late-source'],seconds=30,paired_preflight={'names':['late-source']})
        self.assertTrue(result['timed_out'])
        item=result['paired_timing'][0]['checkout']
        self.assertIsNotNone(item['submitted'])
        self.assertEqual(item['state'],'not_started')
        for key in ('started','ended','attached'):self.assertIsNone(item[key])

    def test_paired_timing_distinguishes_rejected_checkout(self):
        names=['private-one','private-two']
        for name in names:self.reg.put(self.plan(name))
        class Controller(Station):
            def accept(self,name,*args,**kwargs):
                if name==names[0]:raise Halt('private-diagnostic')
                super().accept(name,*args,**kwargs)
        result=Controller(self.reg,self.build).run(names,paired_preflight={'names':names})
        self.assertEqual(result['errors'],{'private-one':'Halt'})
        timing=result['paired_timing']
        self.assertNotIn('private',json.dumps(timing))
        self.assertEqual(timing[0]['checkout']['state'],'rejected')
        self.assertIsNotNone(timing[0]['checkout']['ended'])
        self.assertIsNone(timing[0]['checkout']['attached'])
        self.assertEqual(timing[1]['checkout']['state'],'attached')

    def test_prioritize_only_immediately_releasing_aggregate(self):
        from graph import unlock_count
        self.actions['aggregate']=Action(lambda _:Result({'failed':[],'skipped':[]}))
        for name in ('gate','another','fast'):
            self.reg.put(self.plan(name))
        self.reg.put(self.plan('next',after=('gate','another')))
        gate=self.flow('gate',[Spec('summary','aggregate')])
        another=self.flow('another',[Spec('summary','aggregate')])
        fast=self.flow('fast',[Spec('task','run',risk=4)])
        with snapshot(self.db) as c:self.assertEqual(unlock_count(c,'gate'),0)
        another.run()
        with snapshot(self.db) as c:self.assertEqual(unlock_count(c,'gate'),1)
        selected=claim_group([fast,gate],1)
        self.assertEqual(len(selected),1)
        self.assertIs(selected[0][0],gate)

    def test_checked_registration_is_durable(self):
        self.assertTrue(self.reg.put(self.plan('unit1',topics=['B','A'])))
        self.assertFalse(self.reg.put(self.plan('unit1',topics=['A','B','B'])))
        self.assertEqual(Registry(self.db).load('unit1').topics,['A','B'])
        self.assertRaises(Halt,self.reg.put,self.plan('unit1',topics=['C']))
        with self.reg.pool.transaction() as c:c.execute('UPDATE flow_plan SET stamp=?',('wrong',))
        self.assertRaises(Halt,self.reg.load,'unit1')
    def test_stalled_local_proofs_take_one_turn_at_model_saturation(self):
        self.actions['aggregate']=Action(lambda _:Result({'failed':[],'skipped':[]}))
        self.actions['measure']=Action(lambda _:Result({'verdict':'passed'}))
        self.reg.put(self.plan('measures'))
        self.reg.put(self.plan('assess',after=('measures',)))
        busy=self.flow('reviews',[Spec('n'+str(i),'remote',risk=5) for i in range(LIMIT+2)])
        leases=busy.claim_many(LIMIT)
        self.assertEqual(len(leases),LIMIT)
        waiting=self.flow('measures',[Spec(k,'measure',risk=3) for k in ('first','second')]+[
            Spec('close','aggregate',after=('first','second'))])
        with self.reg.pool.transaction() as c:c.execute("UPDATE flow_node SET created=created-45 WHERE run='measures'")
        self.assertIsNone(waiting.claim())
        busy._execute(leases[0])
        self.assertIsNone(busy.claim())
        task=waiting.claim()
        self.assertEqual(task[0].key,'measures:first')
        busy._execute(leases[1])
        self.assertIsNone(waiting.claim())
        self.assertEqual(busy.claim()[0].key,'reviews:n'+str(LIMIT))
        waiting._execute(task)
    def test_invalid_definition_rejected_before_invocation(self):
        for p in [self.plan('bad',mode='command'),self.plan('bad',linux=1),self.plan('malformed',topics=['../']),
                  self.plan('bad',mode='focus',topics=['A']),self.plan('../outside')]:
            with self.assertRaises(ValueError):self.reg.put(p)
        self.assertEqual(self.reg.pending(),[])
    def test_pause_drain_resume_and_supersede(self):
        for key in ['first','other']:self.reg.put(self.plan(key))
        f,_=self.build(self.plan('first'))
        f.pause()
        self.assertEqual(self.reg.pending(),['other'])
        result=Station(self.reg,self.build).run(discover=True)
        self.assertTrue(result['finished'])
        self.assertEqual(set(result['batches']),{'other'})
        self.assertEqual(Station(self.reg,self.build).run(['first'],resume=True)['batches']['first']['stage'],'done')
        self.assertEqual(self.reg.pending(),[])
        self.assertEqual(transition(self.db,'first','supersede'),'stale')
        with self.assertRaises(ValueError):Station(self.reg,self.build).run(['first'],resume=True)
    def test_no_unbounded_retry_of_failed_local_work(self):
        def fail(ctx):raise Halt('needs device')
        self.actions['run']=Action(fail)
        self.reg.put(self.plan('proof'))
        self.assertFalse(Station(self.reg,self.build).run(discover=True)['finished'])
        self.assertEqual(inspect_task('proof:end',self.db)['item']['wait'],['proof:start'])
        self.assertFalse(Station(self.reg,self.build).run(['proof'],retry=True)['finished'])
        detail=inspect_task('proof:start',self.db)
        self.assertEqual(detail['item']['attempt'],1)
        self.assertNotIn('note',detail['events'][-1])
        self.assertFalse(audit_proofs('proof',self.db)['passed'])
    def test_cross_process_offer_prefers_key_that_unlocks_more(self):
        keep=self.flow('hold',[Spec('x'+str(i),'run') for i in range(LIMIT)])
        busy=keep.claim_many(LIMIT)
        blocker=self.flow('unlock',[Spec('first','write'),Spec('next','run',after=('first',),risk=5)])
        routine=self.flow('other',[Spec('plain','write',risk=3),Spec('free','run',risk=1)])
        self.assertIsNone(blocker.claim())
        keep._execute(busy[0])
        self.assertIsNone(routine.claim())
        keep._execute(busy[1])
        self.assertEqual(routine.claim()[0].key,'other:free')
        self.assertEqual(blocker.claim()[0].key,'unlock:first')
    def test_expired_offer_and_paused_dispatcher_cannot_starve_work(self):
        for name,action in [('paused','pause'),('inactive','expire')]:
            db=self.db=self.dir/(name+'.db')
            keep=self.flow('hold',[Spec('x'+str(i),'run') for i in range(LIMIT)])
            busy=keep.claim_many(LIMIT)
            blocker=self.flow(name,[Spec('first','run',risk=5)])
            low=self.flow('low',[Spec('plain','run')])
            self.assertIsNone(blocker.claim())
            keep._execute(busy[0])
            self.assertIsNone(low.claim())
            if action=='pause':blocker.pause()
            else:
                with blocker.transaction() as c:c.execute("UPDATE flow_offer SET expires=0")
            self.assertEqual(low.claim()[0].key,'low:plain')
    def test_mixed_fleets_do_not_bury_local_checks_during_provider_recovery(self):
        now=time.time()
        ticket=self.window.enter(now-66)
        self.window.limited(ticket,now-65)
        workers=self.flow('agents',[Spec('a'+str(i),'remote',risk=5) for i in range(LIMIT)])
        second=self.flow('parallel',[Spec('b'+str(i),'remote',risk=5) for i in range(LIMIT)])
        local=self.flow('local',[Spec('unit','run')])
        probe=workers.claim_many(LIMIT)
        self.assertEqual(len(probe),1)
        self.assertIsNone(second.claim())
        self.assertEqual(local.claim()[0].key,'local:unit')
        self.window.success(self.window.enter(now))
        # The probe occupies a slot until its worker publishes.
        self.assertEqual(len(second.claim_many(LIMIT)),min(5,LIMIT)-1)
        self.assertFalse(workers.claim_many(LIMIT))
        workers._execute(probe[0])
        self.assertEqual(len(workers.claim_many(LIMIT)),1)
        with snapshot(self.db) as c:self.assertEqual(c.execute('SELECT count(*) FROM flow_remote').fetchone()[0],min(5,LIMIT))
        self.assertEqual(remote_limit(self.window.status(),now+120),LIMIT)
    def test_two_fleets_share_active_lease_bound(self):
        x=self.flow('left',[Spec('x'+str(i),'remote') for i in range(LIMIT)])
        y=self.flow('right',[Spec('y'+str(i),'remote') for i in range(LIMIT)])
        with ThreadPoolExecutor(max_workers=2) as pool:
            claims=list(pool.map(lambda p:p.claim_many(LIMIT),[x,y]))
        self.assertEqual(sum(map(len,claims)),LIMIT)
        for p,batch in zip((x,y),claims):
            for claim in batch:p._execute(claim)
        self.assertEqual(set(Fleet([x,y]).run()['right'].values()),{'done'})
    def test_old_workers_do_not_delay_single_probe_after_window(self):
        x=self.flow('old',[Spec('old'+str(i),'remote') for i in range(3)])
        old=x.claim_many(3)
        now=time.time()
        self.window.limited(self.window.enter(now-100),now-95)
        y=self.flow('new',[Spec('new'+str(i),'remote') for i in range(8)])
        z=self.flow('more',[Spec('again','remote')])
        probe=y.claim_many(8)
        self.assertEqual(len(probe),1)
        self.assertIsNone(z.claim())
        self.assertIsNone(y.claim())
        self.window.success(self.window.enter(now))
        y._execute(probe[0])
        self.assertEqual(len(y.claim_many(8)),2)
        with snapshot(self.db) as c:self.assertEqual(c.execute('SELECT count(*) FROM flow_probe').fetchone()[0],0)
    def test_summarize_negative_observation_even_when_all_jobs_finished(self):
        self.actions['aggregate']=Action(lambda ctx:Result(dict(counts={'skipped':1},skipped=['device'],failed=[])))
        p=self.flow('set',[Spec('summary','aggregate')])
        self.assertEqual(p.run(),{'summary':'done'})
        with snapshot(self.db) as c:
            group=nodes(c,'set')
            self.assertEqual(group['stage'],'incomplete')
            self.assertEqual(group['outcome']['skipped'],['device'])
    def test_reject_forged_receipt_and_ignore_instant_deferrals(self):
        self.assertEqual(check_links([{'path':'../../oops','sha256':'aaa'}]),{'(invalid path)':'invalid'})
        f=self.dir/'usage'
        f.write_text('\n'.join(json.dumps(dict(begin=a,end=b,slot=i)) for i,(a,b) in enumerate([(1,2),(2,3),(2.1,2.12),(2.1,2.9)])))
        self.assertEqual(timing(f)['peak'],2)
        self.assertEqual(timing(f)['calls'],3)

if __name__=='__main__':unittest.main()
