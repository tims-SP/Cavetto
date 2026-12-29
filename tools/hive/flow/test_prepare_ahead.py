"""Warming may stage preflight files, never register runnable downstream jobs or evidence."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch,Mock
import json,threading,time,unittest
from graph import LIMIT,Action,Flow,Spec,Halt,Result,rank
from station import Plan,Registry,Station
import test_autonomy as fixture
from field_intake import make
from ledger import snapshot
import prepare_ahead as ahead
import route_context as route

class SharedPreparation(unittest.TestCase):
    setUp=fixture.AutonomyTests.setUp
    build=fixture.AutonomyTests.build

    @staticmethod
    def selection(cases=2*LIMIT):
        names=['field','assess','proposal','triage']
        return dict(names=names,added=names,batches=[dict(field='field',assessment='assess',cases=cases)],
                    proposals=dict(name='proposal',field='field',resuming=False),
                    triage=dict(name='triage',field='field',resuming=False,topics=['M2-EXAMPLE']))

    def test_only_fresh_exact_shared_source_qualifies(self):
        s=self.selection()
        names=s['names']
        self.assertEqual(ahead.shared_triage(s,names),'triage')
        for other in (None,dict(s,added=names[:2]),dict(s,triage=None),dict(s,proposals=None),
                      dict(s,batches=s['batches']*2),dict(s,proposals=dict(s['proposals'],field='old')),
                      dict(s,triage=dict(s['triage'],field='old')),dict(s,triage=dict(s['triage'],resuming=True)),
                      dict(s,proposals=dict(s['proposals'],resuming=True))):
            self.assertIsNone(ahead.shared_triage(other,names))
        for requested in (names[:-1],names[::-1],['previous',*names]):
            self.assertIsNone(ahead.shared_triage(s,requested))

    def test_only_two_full_waves_against_at_most_one_wave_of_triage(self):
        s=self.selection()
        topics=['M2-'+str(i) for i in range(LIMIT//2)]
        s['triage']['topics']=topics
        self.assertEqual(ahead.shared_triage(s,s['names']),'triage')
        for cases in (None,True,'71',1,LIMIT,2*LIMIT-1):
            small=dict(s,batches=[dict(s['batches'][0],cases=cases)])
            self.assertIsNone(ahead.shared_triage(small,s['names']))
        for count in (None,[],[*topics,'M1-OTHER']):
            other=dict(s,triage=dict(s['triage'],topics=count))
            self.assertIsNone(ahead.shared_triage(other,s['names']))

    def exercise(self,*,manual=False,fail=False,expire=False,broken=False,finish=False,cases=2*LIMIT):
        field=Plan('field','e'*40,topics=('M1-RUNE',),base='a'*40,workers=LIMIT)
        def observer(name,mode):
            return Plan(name,field.revision,mode,topics=field.topics,base=field.base,
                        observation=field.name,contract='d'*64)
        plans=(field,make('assess',field),observer('proposal','proposals'),observer('triage','routes'))
        for p in plans:self.reg.put(p)
        names=[p.name for p in plans]
        started,release,expired=threading.Event(),threading.Event(),threading.Event()
        complete=threading.Event()
        gates=self.reg.blocked
        def blocked(only=None):
            pending=gates(only)
            if 'assess' not in pending:complete.set()
            return pending
        order=[]
        def aggregate(ctx):
            started.set()
            if not release.wait(4):raise Halt('triage starved')
            return Result(dict(skipped=[],failed=['case'] if fail else []))
        self.actions['aggregate']=Action(aggregate)
        def load(p):
            if p.name=='proposal' and not started.wait(4):raise Halt('field not started')
            if p.name=='triage':
                order.append('triage')
                release.set()
            if p.name=='assess':order.append('assess')
            return self.build(p,'aggregate' if p.name=='field' else 'run')
        def warm(p,parent):
            order.append('warm')
            if expire:
                expired.set()
                release.set()
            if finish:
                release.set()
                if not complete.wait(4):raise Halt('field not joined')
            if broken:raise Halt('preflight unavailable')
        with patch('station.build',load),patch('model_session.provider.locked',return_value=False),\
             patch('prepare_ahead.exclusive'),patch('assessment_gate.prepare',side_effect=warm),\
             patch.object(self.reg,'blocked',blocked),patch('station.time') as clock:
            clock.time.side_effect=lambda:time.time()+(120 if expired.is_set() else 0)
            outcome=Station(self.reg,load).run(names,initial=None if manual else self.selection(cases),seconds=60)
        return order,outcome

    def test_warm_before_shared_triage_without_waiting_for_the_field_to_finish(self):
        order,out=self.exercise()
        self.assertTrue(out['finished'],out)
        self.assertEqual(order,['warm','triage','assess'])

    def test_manual_admission_retains_checkout_priority(self):
        order,out=self.exercise(manual=True)
        self.assertTrue(out['finished'],out)
        self.assertEqual(order[0],'triage')

    def test_short_automatic_batch_retains_checkout_priority(self):
        order,out=self.exercise(cases=LIMIT)
        self.assertTrue(out['finished'],out)
        self.assertEqual(order[0],'triage')

    def test_completed_parent_still_requires_normal_assessment_build_before_triage(self):
        order,out=self.exercise(finish=True)
        self.assertTrue(out['finished'],out)
        self.assertIn('prepared_at',out['prepared']['assess'])
        self.assertEqual(order,['warm','assess','triage'])

    def test_expiry_during_warmup_never_starts_held_checkout(self):
        order,out=self.exercise(expire=True)
        self.assertTrue(out['timed_out'],out)
        self.assertEqual(order,['warm'])

    def test_failed_measure_does_not_authorize_warmed_assessment(self):
        order,out=self.exercise(fail=True)
        self.assertFalse(out['finished'],out)
        self.assertEqual(out['waiting'],{'assess':{'field':'incomplete'}})
        self.assertEqual(order,['warm','triage'])

    def test_preflight_failure_releases_triage_and_keeps_normal_build(self):
        order,out=self.exercise(broken=True)
        self.assertEqual(out['prepared'],{'assess':{'deferred':'Halt'}})
        self.assertEqual(order,['warm','triage','assess'])

    def dual_selection(self,workers=LIMIT,mode='proposals'):
        other=Plan('secondary','e'*40,topics=('M1-RUNE',),base='a'*40,workers=workers)
        origin=Plan('primary',other.revision,topics=('M1-SHELL',),base=other.base,workers=LIMIT)
        observer=Plan('observer',origin.revision,mode,topics=origin.topics,base=origin.base,
                      observation=origin.name,contract='b'*64)
        plans=(origin,make('first',origin),other,make('second',other),observer)
        for p in plans:self.reg.put(p)
        names=[p.name for p in plans]
        return dict(names=names,added=names,revision=origin.revision,
                    batches=[dict(field=origin.name),dict(field=other.name)])

    def test_parallel_preparation_requires_two_new_full_capacity_sources(self):
        selected=self.dual_selection(mode='routes')
        names=selected['names']
        self.assertEqual(ahead.independent_pair(self.reg,selected,names),
                         ('observer',{'primary','secondary'},('second','secondary')))
        for bad in (None,dict(selected,added=names[:-1]),dict(selected,revision='d'*40)):
            self.assertIsNone(ahead.independent_pair(self.reg,bad,names))
        self.assertIsNone(ahead.independent_pair(self.reg,selected,[*names,'extra']))
        with self.reg.pool.transaction() as c:
            c.execute("UPDATE flow_plan SET stamp='' WHERE name='observer'")
        self.assertIsNone(ahead.independent_pair(self.reg,selected,names))

    def test_smaller_worker_limit_does_not_start_parallel_preparation(self):
        selected=self.dual_selection(LIMIT-1)
        self.assertIsNone(ahead.independent_pair(self.reg,selected,selected['names']))

    def dual(self, *, fail=False, broken=False, expire=False, ready=False):
        selected=self.dual_selection()
        names=selected['names']
        running,started,release,expired=(threading.Event() for _ in range(4))
        overlap=[]
        def aggregate(ctx):
            if not release.wait(5):raise Halt('missing observer')
            return Result(dict(skipped=[],failed=['case'] if fail else []))
        self.actions['aggregate']=Action(aggregate)
        def load(p):
            if p.mode=='proposals':
                running.set()
                started.wait(4)
                release.set()
            if ready and p.name=='secondary':
                pool,summary=self.build(p,'aggregate')
                pool.finish(pool.claim(),Result(dict(skipped=[],failed=[])))
                return pool,summary
            if ready and p.name=='second':
                if not release.is_set():overlap.append(('checkout',p.name))
                started.set()
            return self.build(p,'aggregate' if p.mode=='test' else 'run')
        def warm(p,parent):
            if not running.wait(4):raise Halt('observer not started')
            if not release.is_set():
                overlap.append((p.name,parent.name))
                if expire:expired.set()
                started.set()
            if broken:raise Halt('preflight unavailable')
        with patch('station.build',load),patch('model_session.provider.locked',return_value=False),\
             patch('prepare_ahead.exclusive'),patch('assessment_gate.prepare',side_effect=warm),\
             patch('station.time') as clock:
            clock.time.side_effect=lambda:time.time()+(120 if expired.is_set() else 0)
            result=Station(self.reg,load).run(names,initial=selected,seconds=60)
        return overlap,result

    def test_only_warms_independent_source_while_observer_prepares(self):
        overlap,out=self.dual()
        self.assertEqual(overlap,[('second','secondary')])
        self.assertTrue(out['finished'],out)
        self.assertCountEqual(self.built,['primary','secondary','observer','first','second'])

    def test_ready_checkout_keeps_priority_over_warmup(self):
        overlap,out=self.dual(ready=True)
        self.assertEqual(overlap,[('checkout','second')])
        self.assertNotIn('second',out['prepared'])
        self.assertTrue(out['finished'],out)

    def test_failed_concurrent_preflight_still_uses_normal_checkout(self):
        overlap,out=self.dual(broken=True)
        self.assertEqual(overlap,[('second','secondary')])
        self.assertEqual(out['prepared']['second'],{'deferred':'Halt'})
        self.assertTrue(out['finished'],out)
        self.assertEqual(self.built.count('second'),1)

    def test_independent_warmup_cannot_release_failed_field(self):
        overlap,out=self.dual(fail=True)
        self.assertEqual(overlap,[('second','secondary')])
        self.assertFalse(out['finished'],out)
        self.assertEqual(out['waiting']['second'],{'secondary':'incomplete'})
        self.assertNotIn('second',self.built)

    def test_expired_independent_warmup_never_starts_review(self):
        overlap,out=self.dual(expire=True)
        self.assertEqual(overlap,[('second','secondary')])
        self.assertTrue(out['timed_out'],out)
        self.assertNotIn('second',self.built)

class WarmOrder(unittest.TestCase):
    setUp=fixture.AutonomyTests.setUp

    def pair(self,name,total,done=0,*,risk=3,revision='a'*40,base='b'*40):
        source=Plan(name,revision,topics=('M1-RUNE',),base=base)
        review=make(name+'-review',source)
        self.reg.put(source)
        self.reg.put(review)
        pool=Flow(self.db,name,revision,base,{'measure':Action(lambda _:Result({}))},window=self.window)
        pool.add([Spec('case'+str(j),'measure',risk=risk) for j in range(total)])
        for _ in range(done):
            pool.finish(pool.claim(),Result({}))
        return review.name,name

    def pick(self,*pairs,discover=False,fresh=None,comparison=None):
        return ahead.select(self.reg,[k for k,_ in pairs],[v for _,v in pairs],
                            self.reg.blocked(),set(),discover=discover,
                            fresh=set(pairs) if fresh is None else fresh,comparison=comparison)

    def test_only_advantage_changes_order_regardless_of_input_order(self):
        small=self.pair('a',2)
        large=self.pair('z',4,3)
        self.assertEqual(self.pick(small,large),[large,small])
        self.assertEqual(self.pick(large,small),[large,small])
        self.assertEqual(self.pick(small,large,discover=True),[small,large])
        self.assertEqual(self.pick(small,large,fresh={(small[0],'other'),large}),[small,large])
        self.assertEqual(self.pick(large),[large])
        third=self.pair('c',2)
        self.assertEqual(self.pick(small,large,third),[small,third,large])

    def test_no_swap_across_versions_priorities_or_without_both_advantages(self):
        small=self.pair('a',3,risk=4)
        for other in (self.pair('b',4,3,revision='c'*40,risk=4),
                      self.pair('c',4,3,base='d'*40,risk=4),
                      self.pair('d',4,3,risk=3),
                      self.pair('e',3,2,risk=4),
                      self.pair('f',5,2,risk=4),
                      self.pair('g',5,1,risk=4)):
            with self.subTest(other=other):
                self.assertEqual(self.pick(other,small),[small,other])

    def test_cross_version_or_missing_measures_are_not_a_comparison(self):
        first=self.pair('a',2)
        for other in (self.pair('b',4,3,revision='c'*40),self.pair('c',4,3,base='d'*40)):
            comparison={}
            self.assertEqual(self.pick(first,other,comparison=comparison),[first,other])
            self.assertEqual(comparison,{})
        with snapshot(self.db) as c:
            comparison={}
            self.assertFalse(ahead.prefer_second(c,'a','absent',comparison))
            self.assertEqual(comparison,{})

    def test_ineligible_or_started_reviews_do_not_enter_the_tie(self):
        small=self.pair('a',2)
        failed=self.pair('b',4,3)
        started=self.pair('c',4,3)
        with self.reg.pool.transaction() as c:
            c.execute("UPDATE job SET state='blocked' WHERE id='b:case3'")
        Flow(self.db,started[0],'a'*40,'b'*40,self.actions,window=self.window)
        self.assertEqual(self.pick(small,failed),[small])
        self.assertEqual(self.pick(small,started),[small])

class Ahead(unittest.TestCase):
    def setUp(self):
        tmp=TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        self.reg=Registry(self.root/'db')
        self.parent=Plan('field','e'*40,topics=('M1-RUNE',),base='a'*40)
        self.child=make('assess',self.parent)
        for item in (self.parent,self.child):self.reg.put(item)
        self.actions={'aggregate':Action(lambda ctx:Result(dict(skipped=[],failed=[])))}
        self.f=Flow(self.reg.db,'field',self.parent.revision,self.parent.base,self.actions)
        self.f.add([Spec('summary','aggregate')])
    def pick(self,requested=('assess',),attached=('field',),attempted=(),discover=False,blocked=None):
        return ahead.select(self.reg,requested,attached,self.reg.blocked() if blocked is None else blocked,
                            attempted,discover)
    def test_warm_never_grants_credit_or_spends_slot(self):
        self.assertEqual(self.pick(),[('assess','field')])
        self.assertFalse(self.pick(requested=()))
        self.assertTrue(self.pick(requested=(),discover=True))
        self.assertFalse(self.pick(attached=()))
        self.assertFalse(self.pick(attempted=('assess',)))
        for status in ('incomplete','stale','paused','blocked','review'):
            self.assertFalse(self.pick(blocked={'assess':{'field':status}}))
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            outcome=ahead.prepare(self.reg,'assess','field')
            self.assertIn('prepared_at',outcome)
            preflight.assert_called_once()
            self.assertEqual([p.record() for p in preflight.call_args.args],
                             [self.child.record(),self.parent.record()])
        with snapshot(self.reg.db) as c:
            self.assertEqual(c.execute('SELECT count(*) FROM flow_run').fetchone()[0],1)
            self.assertEqual(c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0],0)
        self.assertEqual(self.reg.blocked(),{'assess':{'field':'pending'}})
        self.f.run()
        self.assertFalse(self.pick())
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            self.assertEqual(ahead.prepare(self.reg,'assess','field'),'deferred')
            preflight.assert_not_called()
    def test_pause_invalidates_previously_selected_work(self):
        old=self.reg.blocked()
        self.f.pause()
        self.assertFalse(self.pick(blocked=old))
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            self.assertEqual(ahead.prepare(self.reg,'assess','field'),'deferred')
            preflight.assert_not_called()
    def test_blocked_sibling_invalidates_stale_offer(self):
        pending=self.reg.blocked()
        self.f.add([Spec('other','aggregate')])
        with self.reg.pool.transaction() as c:
            c.execute("UPDATE job SET state='blocked' WHERE id='field:other'")
        self.assertFalse(self.pick(blocked=pending))
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            self.assertEqual(ahead.prepare(self.reg,'assess','field'),'deferred')
            preflight.assert_not_called()
    def test_invalid_manifest_never_warms(self):
        with self.reg.pool.transaction() as c:
            c.execute("UPDATE flow_plan SET stamp='bad' WHERE name='assess'")
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            self.assertRaises(Halt,ahead.prepare,self.reg,'assess','field')
            preflight.assert_not_called()

    def test_terminal_gaps_stop_warmup_while_a_platform_retry_is_still_eligible(self):
        barriers = self.reg.blocked()
        self.f.add([Spec('detail','aggregate')])
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            for role in ('linux','device','outcome'):
                with self.subTest(role=role):
                    with self.reg.pool.transaction() as c:
                        c.execute("UPDATE job SET role=?,state='done' WHERE id='field:detail'", (role,))
                    if role=='linux':
                        self.assertEqual(self.pick(blocked=barriers),[('assess','field')])
                    else:
                        self.assertEqual(self.pick(blocked=barriers),[])
                        self.assertEqual(ahead.prepare(self.reg,'assess','field'),'deferred')
            preflight.assert_not_called()
    def test_occupied_child_and_multiple_parents_are_excluded(self):
        self.assertFalse(self.pick(blocked={'assess':{'field':'pending','other':'pending'}}))
        Flow(self.reg.db,'assess',self.parent.revision,self.parent.base,self.actions)
        self.assertFalse(self.pick())
    def test_only_the_actual_join_earns_its_closing_priority(self):
        rows={k:dict(state='ready',risk=1,created=10,ordinal=i,role='aggregate')
              for i,k in enumerate(('one','two','empty','summary','important'))}
        rows['one'].update(state='done');rows['two'].update(state='running')
        rows['important'].update(role='work',risk=5)
        edges={k:[] for k in rows};edges['summary']=['one','two']
        score=rank(rows,edges,list(rows),11)
        self.assertLess(score('important'),score('summary'))
        rows['two'].update(state='done')
        score=rank(rows,edges,list(rows),11)
        self.assertLess(score('summary'),score('important'))
        self.assertLess(score('important'),score('empty'))
        rows['summary'].update(state='waiting')
        self.assertLess(rank(rows,edges,list(rows),11)('important'),rank(rows,edges,list(rows),11)('summary'))
    def test_frozen_context_rejects_changed_certificates(self):
        (self.root/'plans').mkdir()
        reg=Mock();reg.load.return_value=self.parent
        plan=Mock(name='scope',revision=self.parent.revision,base=self.parent.base,topics=self.parent.topics)
        plan.name='case';plan.record.return_value='fixed inputs'
        facts={'suite':dict(task='M1-RUNE',platform='linux',tests=7)}
        with patch('route_context.eligible',return_value=['field']) as available,patch('route_context.evidence',return_value=({'sha256':'a'},facts)) as evidence:
            expected=route.freeze(reg,plan,root=self.root)
            self.assertEqual(expected[1]['M1-RUNE']['suite'],[('field','linux',7)])
            available.return_value=['field','late']
            self.assertEqual(route.freeze(reg,plan,root=self.root),expected)
            reg.load.assert_called_with('field')
            evidence.return_value=({'sha256':'other'},facts)
            self.assertRaises(Halt,route.freeze,reg,plan,root=self.root)
            available.return_value=['late']
            self.assertRaises(Halt,route.freeze,reg,plan,root=self.root)
