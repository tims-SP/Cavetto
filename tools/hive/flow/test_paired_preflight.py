"""Opt-in ordering can only defer a small, independent, newly admitted observer."""
from concurrent.futures import ThreadPoolExecutor
import json
import threading
import time
import unittest
from unittest.mock import patch

from field_intake import make, preflight
from graph import Action, Halt, LIMIT, Result
from ledger import transition
from live import main
from station import Plan, Station
import prepare_ahead
import test_autonomy as fixture


class PairedPreflight(unittest.TestCase):
    setUp = fixture.AutonomyTests.setUp
    build = fixture.AutonomyTests.build

    def selection(self, *, same=False, topics=2, workers=4):
        base, revision = 'a'*40, 'e'*40
        def field(name, topic):
            return Plan(name, revision, topics=[topic], base=base, workers=workers)
        a, b = field('primary','M1-SHELL'), field('secondary','M1-RUNE')
        large = Plan('large', revision, 'proposals', topics=a.topics, observation=a.name, base=base, contract='b'*64)
        small = Plan('small', revision, 'routes', topics=['M2-'+str(i) for i in range(topics)],
                     observation=a.name if same else b.name, base=base, contract='c'*64)
        plans = (a, make('first',a), b, make('second',b), large, small)
        for p in plans:
            self.reg.put(p)
        names = [p.name for p in plans]
        def row(p):
            return dict(name=p.name,field=p.observation,topics=p.topics,resuming=False)
        return dict(names=names, added=names, field_workers=workers, revision=revision, base=base,
                    batches=[dict(field=a.name,assessment='first'),dict(field=b.name,assessment='second')],
                    proposals=row(large), triage=row(small))

    def hint(self, initial, count=LIMIT):
        with patch('proposals.bindings',return_value=range(count)):
            return prepare_ahead.paired_preflight(self.reg,initial,initial['names'])

    def test_exact_fresh_selection_and_registered_plans(self):
        s = self.selection(topics=LIMIT//4)
        self.assertEqual(self.hint(s), ('large','small'))
        self.assertIsNone(self.hint(s,LIMIT-1))
        for bad in (dict(s,added=s['names'][:-1]),dict(s,base='d'*40),dict(s,revision='f'*40),
                    dict(s,batches=s['batches'][::-1]),dict(s,batches=1),dict(s,field_workers=1),
                    dict(s,resuming=['secondary']),dict(s,pending_reviews=['first']),
                    dict(s,proposals=dict(s['proposals'],resuming=True)),
                    dict(s,triage=dict(s['triage'],field='primary')),
                    dict(s,triage=dict(s['triage'],topics=[])),dict(s,proposals=None)):
            with self.subTest(selection=bad):
                self.assertIsNone(self.hint(bad))
        with self.reg.pool.transaction() as c:
            c.execute("UPDATE flow_plan SET stamp='' WHERE name='first'")
        self.assertIsNone(self.hint(s))

    def test_no_pair_on_shared_checkout(self):
        self.assertIsNone(self.hint(self.selection(same=True)))

    def test_small_including_challenges_must_fit_half_a_wave(self):
        self.assertIsNone(self.hint(self.selection(topics=LIMIT//4+1)))

    def test_an_existing_run_is_not_fresh(self):
        s = self.selection()
        self.build(self.reg.load('primary'))
        self.assertIsNone(self.hint(s))

    def exercise(self, *, enabled=True, fail=False, expire=False, after_proposal=None):
        s = self.selection()
        finished, release, expired = (threading.Event() for _ in range(3))
        order = []
        def aggregate(ctx):
            if not release.wait(5):
                raise Halt('triage did not start')
            return Result(dict(skipped=[],failed=[]))
        self.actions['aggregate'] = Action(aggregate)
        def load(p, *, paired=None, cache=None):
            if p.mode in ("proposals","routes"):
                self.assertEqual(paired is not None, enabled and (p.mode=="proposals" or not (fail or after_proposal)))
                if paired:
                    self.assertTrue(paired.submit(lambda:True).result(timeout=3))
            if p.mode=='proposals':
                if not enabled and not release.wait(4):
                    raise Halt('expected overlapping observer')
                if expire:
                    expired.set()
                    release.set()
                finished.set()
                if fail:
                    raise Halt('failed preflight')
            if p.mode=='routes':
                order.append(('small',finished.is_set(),'large' in station.checks))
                release.set()
            return self.build(p,'aggregate' if p.mode=='test' else 'run')
        with patch('station.build',load), patch('model_session.provider.locked',return_value=False), \
                patch('proposals.bindings',return_value=range(LIMIT)), patch('prepare_ahead.exclusive'), \
                patch('assessment_gate.prepare'), patch('station.time') as clock:
            clock.time.side_effect = lambda:time.time()+(120 if expired.is_set() else 0)
            class Controller(Station):
                def accept(self, name, prepared, **options):
                    super().accept(name, prepared, **options)
                    if name == 'large' and after_proposal:
                        after_proposal()
            station = Controller(self.reg,load)
            out = station.run(s['names'],paired_preflight=s if enabled else None,seconds=60)
        return order,out

    def first_warmup(self, *, enabled=True, resumed=False, fail=False, keep=False, started=None):
        # The first observer wave is too small to reserve two threads. Keep
        # both sources pending until Station chooses its single warmup.
        from graph import Flow, Spec
        selection = self.selection()
        if resumed:
            selection['resuming'] = ['primary']
        if keep:
            # Declaration order differs from the old review-name order.
            selection['batches'].reverse()
            names = selection['names']
            selection['names'] = selection['added'] = names[2:4]+names[:2]+names[4:]
        started = started or threading.Event()
        order = []
        def measure(ctx):
            if not started.wait(5):
                raise Halt('no warmup attempted')
            return Result({})
        def load(p):
            if p.mode != 'test':
                return self.build(p)
            pool = Flow(self.db,p.name,p.revision,p.base,{'measure':Action(measure)},window=self.window)
            larger = 'primary' if keep else 'secondary'
            count, done = (4,3) if p.name == larger else (2,0)
            pool.add([Spec('case'+str(j),'measure') for j in range(count)])
            for _ in range(done):
                pool.finish(pool.claim(),Result({}))
            return pool, None
        def warm(p,parent):
            order.append((p.name,parent.name))
            started.set()
            if fail:
                raise Halt('unavailable preflight')
        with patch('station.build',load), patch('model_session.provider.locked',return_value=False), \
                patch('proposals.bindings',return_value=range(LIMIT-1)), patch('prepare_ahead.exclusive'), \
                patch('assessment_gate.prepare',side_effect=warm):
            out = Station(self.reg,load).run(selection['names'],paired_preflight=selection if enabled else None,seconds=30)
        self.assertTrue(out['finished'],out)
        self.assertFalse(out.get('paired_reservations'))
        self.assertCountEqual(self.built,['large','small','first','second'])
        return order[0],out

    def observer_gap(self, *, busy='large', stale=None, primary_risk=1):
        """Hold one observer through the first dispatch after the other attaches."""
        from graph import Flow, Spec, claim_group
        s = self.selection()
        ready = 'small' if busy=='large' else 'large'
        attached, release, settle, expired = (threading.Event() for _ in range(4))
        offered, finalized = [], threading.Event()
        def measure(ctx):
            if not settle.wait(6):raise Halt('no preparation')
            return Result({})
        def load(p):
            if p.mode=='test':
                pool = Flow(self.db,p.name,p.revision,p.base,{'measure':Action(measure)},window=self.window)
                big = p.name=='secondary'
                count, risk = (4,1) if big else (2,primary_risk)
                pool.add([Spec(str(i),'measure',risk=risk) for i in range(count)])
                if big:
                    for _ in range(3):pool.finish(pool.claim(),Result({}))
                    if stale=='completed':
                        finish=pool.finish
                        def mark(*args,**kw):
                            result=finish(*args,**kw)
                            finalized.set()
                            return result
                        pool.finish=mark
                return pool,None
            if p.name==busy and not release.wait(6):raise Halt('observer stayed blocked')
            if p.name==ready:
                if not attached.wait(6):raise Halt('missing fields')
                if stale=='failure':raise Halt('failed observer')
            return self.build(p)
        class Controller(Station):
            def accept(self,name,prepared,**options):
                super().accept(name,prepared,**options)
                if name!=ready:return
                if stale=='completed':
                    settle.set()
                    if not finalized.wait(6):raise Halt('field did not finish')
                if stale=='superseded':transition(self.registry.db,name,'supersede')
                if stale=='revision':
                    with self.registry.pool.transaction() as c:
                        c.execute("UPDATE flow_run SET revision=? WHERE name=?",('f'*40,name))
                if stale=='expiry':
                    expired.set()
                    settle.set()
                    release.set()
        def dispatch(*args,**kw):
            if {'primary','secondary'}<=station.checks.keys():attached.set()
            if ready in station.checks or ready in station.errors:release.set()
            return claim_group(*args,**kw)
        submit = ThreadPoolExecutor.submit
        def record(pool,operation,*args,**kw):
            if args and args[0] is prepare_ahead.prepare:
                offered.append((args[2],args[3],not release.is_set()))
            return submit(pool,operation,*args,**kw)
        with patch('station.build',load), patch('model_session.provider.locked',return_value=False), \
                patch('proposals.bindings',return_value=range(LIMIT-1)), patch('prepare_ahead.exclusive'), \
                patch('assessment_gate.prepare',side_effect=lambda *_:settle.set()), \
                patch('graph.claim_group',side_effect=dispatch), patch.object(ThreadPoolExecutor,'submit',record), \
                patch('station.time') as clock:
            clock.time.side_effect = lambda:time.time()+(120 if expired.is_set() else 0)
            station = Controller(self.reg,load)
            out = station.run(s['names'],paired_preflight=s,seconds=30)
        self.assertEqual(out['paired_reservations'],[])
        return offered,out

    def test_spare_thread_warms_only_the_selected_free_source(self):
        offers,out = self.observer_gap()
        self.assertTrue(out['finished'],out)
        self.assertEqual(offers[0],('second','secondary',True))
        rows = out['paired_timing']
        review,proposal,triage = rows[3:]
        self.assertLessEqual(triage['checkout']['attached'],review['warmup']['submitted'])
        self.assertLessEqual(review['warmup']['submitted'],proposal['checkout']['ended'])
        self.assertLessEqual(review['warmup']['ended'],review['checkout']['submitted'])
        self.assertEqual(review['warmup']['state'],'returned')
        self.assertNotIn('attached',review['warmup'])
        self.assertEqual(out['warmup_choice'],dict(reordered=True,submitted=2,candidates=[
            dict(batch=1,total=2,pending=2,risk=1),dict(batch=2,total=4,pending=1,risk=1)]))
        self.assertCountEqual(self.built,['large','small','first','second'])

    def test_spare_thread_respects_unreleased_higher_risk_source(self):
        offers,out = self.observer_gap(primary_risk=5)
        self.assertTrue(out['finished'],out)
        self.assertEqual(offers[0],('first','primary',False))
        self.assertFalse(out['warmup_choice']['reordered'])

    def test_spare_thread_can_keep_name_order_while_triage_prepares(self):
        offers,out = self.observer_gap(busy='small',primary_risk=5)
        self.assertTrue(out['finished'],out)
        self.assertEqual(offers[0],('first','primary',True))
        self.assertFalse(out['warmup_choice']['reordered'])

    def test_spare_thread_requires_the_original_observer_revision(self):
        offers,out = self.observer_gap(stale='revision')
        self.assertFalse(any(early for _,_,early in offers))
        self.assertTrue(offers)

    def test_spare_thread_requires_a_live_observer(self):
        offers,out = self.observer_gap(stale='superseded')
        self.assertFalse(any(early for _,_,early in offers))
        self.assertEqual(out['batches']['small']['stage'],'stale')

    def test_spare_thread_cannot_follow_failed_observer(self):
        offers,out = self.observer_gap(stale='failure')
        self.assertFalse(any(early for _,_,early in offers))
        self.assertEqual(out['errors'],{'small':'Halt'})

    def test_spare_thread_respects_expiry_before_submission(self):
        offers,out = self.observer_gap(stale='expiry')
        self.assertTrue(out['timed_out'])
        self.assertFalse(offers)

    def test_spare_thread_yields_to_a_review_ready_at_observer_attachment(self):
        offers,out = self.observer_gap(stale='completed')
        self.assertTrue(out['finished'],out)
        self.assertFalse(any(early or key=='second' for key,_,early in offers))
        self.assertIsNone(out['warmup_choice'])
        self.assertEqual(self.built.count('second'),1)

    def review_gap(self, *, shared=False, fault=None):
        """One source passes while both observers are preparing. Keep its review busy."""
        from graph import claim_group
        s = self.selection(same=shared)
        if fault=='resuming':s['resuming']=['primary']
        both, ready, busy, finish, settle = (threading.Event() for _ in range(5))
        observers = threading.Barrier(2, action=both.set)
        def wait(event):
            if not event.wait(6):raise Halt('unexpected preparation order')
            return Result(dict(failed=[],skipped=[]))
        self.actions.update(fast=Action(lambda ctx:wait(both)),slow=Action(lambda ctx:wait(settle)))
        def load(p):
            if p.mode=='test':
                return self.build(p,'fast' if p.name=='primary' else 'slow')
            if p.mode in ('routes','proposals'):
                observers.wait(6)
                wait(ready if p.name=='large' else busy)
                if p.name=='small' and fault=='observer':raise Halt('broken observer')
            if p.name=='first':
                busy.set()
                wait(finish)
            return self.build(p)
        original = self.reg.blocked
        def blocked(only=None):
            rows=original(only)
            if both.is_set() and 'first' not in rows:ready.set()
            return rows
        def dispatch(*args,**kw):
            if 'small' in station.checks or 'small' in station.errors:finish.set()
            return claim_group(*args,**kw)
        def warm(*_):
            settle.set()
            if fault=='warmup':raise Halt('failed warmup')
        class Controller(Station):
            def accept(self,name,*args,**kw):
                super().accept(name,*args,**kw)
                if name=='small' and fault=='stale':
                    transition(self.registry.db,'large','supersede')
        with patch('station.build',load), patch('model_session.provider.locked',return_value=False), \
                patch('proposals.bindings',return_value=range(LIMIT-1)), patch('prepare_ahead.exclusive'), \
                patch('graph.claim_group',side_effect=dispatch), patch.object(self.reg,'blocked',blocked), \
                patch('assessment_gate.prepare',side_effect=warm):
            station=Controller(self.reg,load)
            out=station.run(s['names'],paired_preflight=s,seconds=30)
        return out

    def test_free_thread_can_warm_while_the_first_review_is_preparing(self):
        out=self.review_gap()
        self.assertTrue(out['finished'],out)
        _,first,_,second,proposal,triage=out['paired_timing']
        self.assertIsNone(first['warmup'])
        self.assertIsNone(out['warmup_choice'])
        self.assertLessEqual(proposal['checkout']['attached'],first['checkout']['submitted'])
        self.assertLessEqual(first['checkout']['submitted'],triage['checkout']['attached'])
        self.assertLessEqual(triage['checkout']['attached'],second['warmup']['submitted'])
        self.assertLess(second['warmup']['submitted'],first['checkout']['ended'])
        self.assertLessEqual(second['warmup']['ended'],second['checkout']['submitted'])
        self.assertEqual(self.built.count('second'),1)

    def test_review_overlap_requires_distinct_sources(self):
        out=self.review_gap(shared=True)
        self.assertTrue(out['finished'],out)
        _,first,_,second,*_=out['paired_timing']
        self.assertLessEqual(first['checkout']['attached'],second['warmup']['submitted'])

    def test_review_overlap_excludes_resumed_sources(self):
        out=self.review_gap(fault='resuming')
        self.assertTrue(out['finished'],out)
        _,first,_,second,*_=out['paired_timing']
        self.assertLessEqual(first['checkout']['attached'],second['warmup']['submitted'])

    def test_review_overlap_requires_live_observers(self):
        out=self.review_gap(fault='stale')
        self.assertEqual(out['batches']['large']['stage'],'stale')
        _,first,_,second,*_=out['paired_timing']
        self.assertLessEqual(first['checkout']['attached'],second['warmup']['submitted'])

    def test_review_overlap_cannot_follow_observer_failure(self):
        out=self.review_gap(fault='observer')
        self.assertEqual(out['errors'],{'small':'Halt'})
        _,first,_,second,*_=out['paired_timing']
        self.assertLessEqual(first['checkout']['attached'],second['warmup']['submitted'])

    def test_overlapping_review_warmup_failure_keeps_both_checkouts(self):
        out=self.review_gap(fault='warmup')
        self.assertTrue(out['finished'],out)
        _,first,_,second,*_=out['paired_timing']
        self.assertLess(second['warmup']['submitted'],first['checkout']['ended'])
        self.assertEqual(second['warmup']['state'],'failed')
        self.assertEqual(first['checkout']['state'],'attached')
        self.assertEqual(second['checkout']['state'],'attached')

    def test_small_proposal_wave_prefers_the_larger_nearly_ready_review(self):
        first,out = self.first_warmup()
        self.assertEqual(first,('second','secondary'))
        self.assertEqual(out['warmup_choice'],dict(reordered=True,submitted=2,candidates=[
            dict(batch=1,total=2,pending=2,risk=1),dict(batch=2,total=4,pending=1,risk=1)]))

    def test_first_by_name_is_not_reported_as_a_swap_even_if_declared_second(self):
        first,out = self.first_warmup(keep=True)
        self.assertEqual(first,('first','primary'))
        self.assertEqual(out['warmup_choice'],dict(reordered=False,submitted=2,candidates=[
            dict(batch=2,total=4,pending=1,risk=1),dict(batch=1,total=2,pending=2,risk=1)]))

    def test_default_keeps_the_original_warmup_order(self):
        first,out = self.first_warmup(enabled=False)
        self.assertEqual(first,('first','primary'))
        self.assertNotIn('warmup_choice',out)
        self.assertNotIn('paired_timing',out)

    def test_resuming_selection_keeps_the_original_warmup_order(self):
        first,out = self.first_warmup(resumed=True)
        self.assertEqual(first,('first','primary'))
        self.assertIsNone(out['warmup_choice'])

    def test_preferred_warmup_failure_keeps_both_normal_checkouts(self):
        first,out = self.first_warmup(fail=True)
        self.assertEqual(first,('second','secondary'))
        self.assertEqual(out['prepared']['second'],{'deferred':'Halt'})
        self.assertEqual(out['warmup_choice']['submitted'],2)
        self.assertEqual(out['paired_timing'][3]['warmup']['state'],'failed')
        self.assertEqual(out['paired_timing'][3]['checkout']['state'],'attached')

    def test_rejected_warmup_submission_still_aborts_the_run(self):
        started = threading.Event()
        submit = ThreadPoolExecutor.submit
        def reject(pool,fn,*args,**kwargs):
            if args and args[0] is prepare_ahead.prepare:
                started.set()
                raise RuntimeError('rejected warmup')
            return submit(pool,fn,*args,**kwargs)
        with patch.object(ThreadPoolExecutor,'submit',reject), self.assertRaisesRegex(RuntimeError,'rejected warmup'):
            self.first_warmup(started=started)

    def test_triage_starts_when_proposal_attaches_without_waiting_for_field_completion(self):
        order,out = self.exercise()
        self.assertEqual(order,[('small',True,True)])
        self.assertEqual(out['paired_reservations'],['large','small'])
        self.assertTrue(out['finished'],out)
        self.assertCountEqual(self.built,['primary','secondary','large','small','first','second'])

    def test_default_can_prepare_both_observers_together(self):
        order,out = self.exercise(enabled=False)
        self.assertEqual(order,[('small',False,False)])
        self.assertNotIn('paired_reservations',out)
        self.assertTrue(out['finished'],out)

    def test_failed_preflight_releases_triage_and_preserves_failure(self):
        order,out = self.exercise(fail=True)
        self.assertEqual(order,[('small',True,False)])
        self.assertEqual(out['paired_reservations'],['large'])
        self.assertFalse(out['finished'])
        self.assertEqual(out['errors'],{'large':'Halt'})
        failed = out['paired_timing'][4]['checkout']
        self.assertEqual(failed['state'],'failed')
        self.assertIsNotNone(failed['ended'])
        self.assertIsNone(failed['attached'])

    def test_superseded_proposal_releases_the_triage_preference(self):
        order,out = self.exercise(after_proposal=lambda: transition(self.db,'large','supersede'))
        self.assertEqual(out['paired_reservations'],['large'])
        self.assertEqual(order,[('small',True,True)])
        self.assertEqual(out['batches']['large']['stage'],'stale')
        self.assertFalse(out['finished'])

    def test_triage_started_elsewhere_keeps_ordinary_preparation(self):
        order,out = self.exercise(after_proposal=lambda: self.build(self.reg.load('small')))
        self.assertEqual(out['paired_reservations'],['large'])
        self.assertEqual(order,[('small',True,True)])
        self.assertTrue(out['finished'],out)

    def test_expiry_does_not_launch_deferred_work(self):
        order,out = self.exercise(expire=True)
        self.assertEqual(order,[])
        self.assertTrue(out['timed_out'])
        proposal,triage = out['paired_timing'][4:]
        self.assertEqual(proposal['checkout']['state'],'returned')
        self.assertIsNone(proposal['checkout']['attached'])
        self.assertIsNone(triage['checkout'])
        self.assertIsNone(out['paired_timing'][1]['unblocked'])
        self.assertFalse(out['finished'])

    def changed(self, *, refill):
        s = self.selection()
        admitted, release = threading.Event(), threading.Event()
        registry = self.reg
        class Router:
            def stamp(self, reg, names, blocked):
                if not refill:
                    return
                if 'extra' in names:
                    admitted.set()
                return 'once'

            def run(self, reg, names, blocked, **kw):
                return ['extra'],{}

        def aggregate(ctx):
            if not release.wait(5):
                raise Halt('expected small checkout')
            return Result(dict(skipped=[],failed=[]))
        self.actions['aggregate'] = Action(aggregate)
        if refill:
            registry.put(Plan('extra',s['revision'],base=s['base']))
        def load(p):
            if refill and p.mode=='test':
                self.assertTrue(admitted.wait(4))
            if not refill and p.name=='secondary':
                pool, summary = self.build(p,'aggregate')
                pool.finish(pool.claim(),Result(dict(skipped=[],failed=[])))
                return pool,summary
            if p.mode=='routes':
                release.set()
            return self.build(p,'aggregate' if p.mode=='test' else 'run')
        with patch('station.build',load), patch('model_session.provider.locked',return_value=False), \
                patch('proposals.bindings',return_value=range(LIMIT)), patch('prepare_ahead.exclusive'), \
                patch('assessment_gate.prepare'):
            out = Station(registry,load).run(s['names'],paired_preflight=s,router=Router(),seconds=30)
        self.assertTrue(out['finished'],out)
        self.assertEqual(out['paired_reservations'],[])
        self.assertCountEqual(self.built,s['names']+(['extra'] if refill else []))
        self.assertEqual(len(out['paired_timing']),len(s['names']))

    def test_refill_releases_preference(self):
        self.changed(refill=True)

    def test_ready_assessment_keeps_checkout_priority(self):
        self.changed(refill=False)

    def check_pair(self, error=None):
        arrived = threading.Barrier(2)
        calls, completed = [], []
        def check(target,repo,key,paths,*,report_seconds):
            report_seconds['audit'] = 10 if key.endswith('-master') else 20
            calls.append((target.revision,target.base,key,paths))
            arrived.wait(4)
            if key==error:
                raise Halt(key)
            completed.append(key)
            return 'reused' if key.endswith('-master') else 'generated'
        def run(pool):
            return preflight('large',self.root,'e'*40,'a'*40,{'b','a'},paired=pool)
        with patch('field_intake.git',side_effect=['e'*40,'']), \
                patch('assessment_gate.prepare_one',side_effect=check), ThreadPoolExecutor(max_workers=2) as pool:
            job = pool.submit(run,pool)
            if error:
                with self.assertRaisesRegex(Halt,error):
                    job.result(timeout=6)
            else:
                receipts = job.result(timeout=6)
                self.assertEqual(receipts['master']['report'], 'reused')
                self.assertEqual(receipts['worker']['report'], 'generated')
                self.assertEqual(receipts['master']['report_seconds'], {'audit': 10})
                self.assertEqual(receipts['worker']['report_seconds'], {'audit': 20})
                self.assertTrue(all(item['seconds'] >= 0 for item in receipts.values()))
            self.assertCountEqual(completed,[n for n in ('large-master','large-worker') if n!=error])
        self.assertCountEqual(calls, [('e'*40,'a'*40,name,['a','b','docs/product/catalog.json'])
                                     for name in ('large-master','large-worker')])

    def test_preflight_uses_both_independent_outputs_before_releasing_the_source(self):
        self.check_pair()
        self.check_pair('large-worker')
        self.check_pair('large-master')

    def test_worker_can_join_a_running_preflight_after_recovery(self):
        arrived, joined = threading.Event(), threading.Event()
        polls, complete = [], []
        def probe(master_done):
            self.assertTrue(arrived.wait(3))
            self.assertFalse(master_done())
            polls.append(True)
            return len(polls) == 2
        def check(target, repo, key, paths, *, report_seconds):
            if key.endswith('-master'):
                arrived.set()
                self.assertTrue(joined.wait(3))
            else:
                self.assertEqual(len(polls), 2)
                joined.set()
            complete.append(key)
            return 'generated'
        with patch('field_intake.git', side_effect=['e'*40,'']), patch('capacity.INTERVAL', .01), \
                patch('assessment_gate.prepare_one', side_effect=check), ThreadPoolExecutor(max_workers=2) as pool:
            future = pool.submit(preflight, 'large', self.root, 'e'*40, 'a'*40, {'a'}, paired=pool, recheck=probe)
            self.assertEqual(set(future.result(timeout=5)), {'master', 'worker'})
        self.assertCountEqual(complete, ['large-master', 'large-worker'])

    def test_quick_or_failed_master_never_waits_for_a_sample(self):
        def unexpected(master_done):
            self.fail('preflight stopped for another sample')
        for failure in (False, True):
            def check(target, repo, key, paths, *, report_seconds):
                if failure:
                    raise Halt('failed master')
                return 'reused'
            with patch('field_intake.git', side_effect=['e'*40,'']), patch('capacity.INTERVAL', 60), \
                    patch('assessment_gate.prepare_one', side_effect=check) as prepare, \
                    ThreadPoolExecutor(max_workers=2) as pool:
                task = pool.submit(preflight, 'large', self.root, 'e'*40, 'a'*40, {'a'}, paired=pool, recheck=unexpected)
                if failure:
                    with self.assertRaisesRegex(Halt, 'failed master'):
                        task.result(timeout=4)
                else:
                    receipt = task.result(timeout=4)['worker']
                    self.assertEqual(receipt['report'], 'reused')
                    self.assertNotIn('report_seconds', receipt)
                self.assertEqual([c.args[2] for c in prepare.call_args_list],
                                 ['large-master'] if failure else ['large-master', 'large-worker'])

    def test_ordinary_preflight_keeps_existing_order_and_clean_tree_gate(self):
        with patch('field_intake.git',side_effect=['e'*40,'dirty','e'*40,'']), \
                patch('assessment_gate.prepare_one') as check:
            with self.assertRaises(Halt):
                preflight('large',self.root,'e'*40,'a'*40,{'a'})
            check.assert_not_called()
            preflight('large',self.root,'e'*40,'a'*40,{'a'})
            self.assertEqual([c.args[2] for c in check.call_args_list],['large-master','large-worker'])

    def test_cli_validates_before_unlock_and_only_forwards_the_applied_plan(self):
        args = ['--auto','4','--auto-workers','--auto-width','--propose','--triage']
        with patch('live.session.unlock') as unlock, patch('sys.stderr'):
            for missing in args[2:]:
                with self.assertRaises(SystemExit):
                    main(['--paired-preflight',*(a for a in args if a!=missing)])
            for flags in ([],['manual'],['--frontier','1'],['--auto','3',*args[2:]]):
                with self.assertRaises(SystemExit):
                    main(['--paired-preflight',*flags])
            unlock.assert_not_called()
        selected = self.selection()
        with patch('live.session.unlock'), patch('live.session.close'), patch('builtins.print') as emit, \
                patch('engine.probe_provider'), patch('live.Station') as station, \
                patch('frontier.autonomous',side_effect=[dict(selected),selected]):
            station.return_value.cache = None
            station.return_value.run.return_value = dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(main([*args,'--paired-preflight']),0)
            kwargs = station.return_value.run.call_args.kwargs
            self.assertIs(kwargs['paired_preflight'],selected)
            self.assertNotIn('initial',kwargs)
            self.assertFalse(any(c.args[0]=='warmup choice' for c in emit.call_args_list))
            self.assertFalse(any(c.args[0]=='paired timing' for c in emit.call_args_list))

    def test_cli_keeps_previous_summaries_and_reports_comparisons_only_when_enabled(self):
        args = ['--auto','4','--auto-workers','--auto-width','--propose','--triage']
        selection = self.selection()
        prior = dict(finished=True,batches={},errors={},waiting={},timed_out=False,
                     prepared={'second':{'seconds':2,'prepared_at':7}},paired_reservations=[],
                     paired_timing=[dict(unblocked=0.2,warmup=None,checkout=None)])
        with patch('live.session.unlock'),patch('live.session.close'),patch('builtins.print') as emit, \
                patch('engine.probe_provider'),patch('live.Station') as station, \
                patch('frontier.autonomous',return_value=selection):
            station.return_value.cache = None
            for enabled,choice in ((True,{'submitted':2}),(True,None),(False,None)):
                emit.reset_mock()
                station.return_value.run.return_value = dict(prior,warmup_choice=choice)
                self.assertEqual(main(args+(['--paired-preflight'] if enabled else [])),0)
                emit.assert_any_call('prepared',json.dumps(prior['prepared']))
                if enabled:emit.assert_any_call('paired reservations','[]')
                lines = [c.args[1] for c in emit.call_args_list if c.args[0]=='warmup choice']
                self.assertEqual(lines,[json.dumps(choice)] if enabled else [])
                timing = [c.args[1] for c in emit.call_args_list if c.args[0]=='paired timing']
                self.assertEqual(timing,[json.dumps(prior['paired_timing'])] if enabled else [])
