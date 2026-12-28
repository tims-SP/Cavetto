"""Local-only planning must never claim model jobs or silently widen test scope."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

from graph import LIMIT, Action, Flow, Halt, Result, Spec
from station import Registry, Plan
import frontier
import cli


class LocalBatchTests(TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.db = Path(folder.name) / 'queue.db'
        self.registry = Registry(self.db)
        self.rev = 'b'*40
        self.rows = [dict(id=name, ready='ready', risk=5, unlocks=[], critical=2, downstream=1)
                     for name in ('M1-SAVE','M1-CI','M1-INSTALL')]
        self.enterContext(patch.object(frontier, 'Registry', wraps=Registry, return_value=self.registry))
        self.enterContext(patch.object(frontier, 'catalog', return_value=self.rows))
        self.enterContext(patch.object(frontier, 'git', side_effect=self.git))
        self.enterContext(patch.object(frontier, 'exclusive'))
        self.enterContext(patch.object(frontier, 'scoped'))
        self.enterContext(patch.object(frontier, 'has_workspace', return_value=False))
        self.enterContext(patch.object(frontier, 'workspace_space', return_value=5*1024**3))
        self.sizes = {}
        self.blobs = self.enterContext(patch('proposals.blob_sizes',
            side_effect=lambda revision, paths: {path: self.sizes.get(path, 1) for path in paths}))

    def git(self, repo, what, *args):
        return self.rev if what == 'rev-parse' else ''

    def pick(self, **kw):
        return frontier.local_batches(width=1, groups=1, workers=LIMIT, topics=(), linux=True, **kw)

    def test_interrupted_local_batch_is_resumed_before_next_reservation(self):
        first = self.pick()
        plan = self.registry.load(first['fields'][0])
        self.assertEqual(plan.workers, LIMIT)
        self.assertEqual(len(first['reviews']), 1)
        self.assertEqual(self.registry.blocked()[first['reviews'][0]].keys(), {plan.name})
        second = self.pick()
        self.assertEqual(second['fields'], first['fields'])
        self.assertEqual(second['resuming'], first['fields'])
        self.assertEqual(second['added'], [])
        self.assertFalse(set(second['fields']) & set(first['reviews']))

    def test_paused_batch_does_not_get_unpaused(self):
        old = self.pick()['fields'][0]
        flow = Flow(self.db, old, self.rev, frontier.BASE, {'start':Action(lambda _:Result({}))})
        flow.add([Spec('read','start')])
        flow.pause()
        self.assertNotIn(old, self.pick()['fields'])
        with flow.transaction() as c:
            self.assertEqual(flow._run(c)['state'], 'paused')

    def test_no_unrelated_or_wider_work(self):
        self.registry.put(Plan('other', self.rev, topics=['M1-SAVE']))
        self.registry.put(Plan('field-no-contract', self.rev, topics=['M1-INSTALL']))
        first = self.pick()
        self.assertEqual(len(first['fields']), 1)
        self.assertEqual(self.registry.load(first['fields'][0]).topics,['M1-CI'])
        empty = frontier.local_batches(width=1, groups=1, workers=LIMIT, topics=['M1-SAVE'], linux=True)
        self.assertFalse(empty['fields'])

    def test_no_invalid_or_dirty_reservation(self):
        for limit in [0, LIMIT+1, True]:
            with self.assertRaises(ValueError):
                frontier.local_batches(width=1, groups=1, workers=limit, topics=(), linux=True)
        with patch.object(frontier, 'git', return_value='changed'), self.assertRaises(Halt):
            self.pick()
        self.assertEqual(self.registry.pending(), [])

    def test_an_interrupted_or_failed_suite_is_not_reported_as_done(self):
        result={'fields':['field-a'], 'reviews':['assess-a'], 'remaining':[]}
        with patch('frontier.local_batches', return_value=result), patch('cli.Station') as station, patch('cli.display'):
            station.return_value.run.return_value = {'finished':False}
            self.assertNotEqual(cli.main(['frontier','--run-local','--workers',str(LIMIT),'--seconds','30']),0)
            station.return_value.run.assert_called_once_with(['field-a'], seconds=30, publish=None)

    def test_no_space_can_never_report_a_pass(self):
        with patch.object(frontier,'workspace_space',return_value=100),patch('cli.Station') as station,patch('cli.display'):
            self.assertNotEqual(cli.main(['frontier','--run-local']),0)
            station.assert_not_called()

    def test_explicit_five_reconnects_to_default_capacity(self):
        first=frontier.local_batches(width=1, groups=1, workers=None, topics=['M1-CI'], linux=True)
        again=frontier.local_batches(width=1, groups=1, workers=min(5,LIMIT), topics=['M1-CI'], linux=True)
        self.assertEqual(again['resuming'],first['fields'])
        self.assertFalse(again['added'])

    def test_no_selection_does_not_turn_a_paused_pair_or_wrong_capacity_into_a_pass(self):
        first = frontier.local_batches(width=1, groups=1, workers=1, topics=['M1-CI'], linux=True)
        field=first['fields'][0]
        with patch('cli.Station') as station,patch('cli.display') as output:
            args=['frontier','--run-local','--topic','M1-CI','--workers']
            if LIMIT>1:
                self.assertNotEqual(cli.main([*args,str(LIMIT)]),0)
            flow=Flow(self.db,field,self.rev,frontier.BASE,{'start':Action(lambda _:Result({}))})
            flow.add([Spec('start','start')])
            flow.pause()
            self.assertNotEqual(cli.main([*args,'1']),0)
            self.assertEqual(output.call_args.args[0]['selection']['reserved'],{'M1-CI':[field]})
            self.assertIsNone(output.call_args.args[0]['local'])
            station.assert_not_called()

    def test_space_lost_after_reservation_defers_only_uninstalled_groups(self):
        first=self.pick()
        field=first['fields'][0]
        with patch.object(frontier,'workspace_space',return_value=100):
            deferred=self.pick()
            self.assertEqual(deferred['fields'],[])
            self.assertEqual(deferred['deferred_space'],[field])
            self.assertFalse(deferred['added'])
            self.assertEqual(self.registry.pending(),[field])
        self.assertEqual(self.pick()['resuming'],[field])

    def test_cold_run_has_priority_over_new_work_and_preserves_its_only_slot(self):
        first=self.pick()
        field=first['fields'][0]
        pool=Flow(self.db,field,self.rev,frontier.BASE,{'start':Action(lambda _:Result({}))})
        pool.add([Spec('start','start')])
        free=frontier.MIB*(frontier.HEADROOM_MIB+frontier.CHECKOUT_MIB)
        with patch.object(frontier,'workspace_space',return_value=free):
            next_run=frontier.local_batches(width=1,groups=2,workers=LIMIT,topics=(),linux=True)
            self.assertEqual(next_run['resuming'],[field])
            self.assertFalse(next_run['added'])
            self.assertEqual(next_run['capacity']['reserved'],1)
        with patch.object(frontier,'workspace_space',return_value=free-1):
            self.assertFalse(self.pick()['fields'])

    def finish_field(self, field, failed=False):
        result={'failed':['x'] if failed else [], 'skipped':[]}
        pool=Flow(self.db,field,self.rev,frontier.BASE,{'aggregate':Action(lambda _:Result(result))})
        pool.add([Spec('summary','aggregate')])
        pool.run()

    def auto(self, groups=3, **options):
        return frontier.autonomous(width=1, groups=groups, workers=LIMIT, **options)

    def test_auto_workers_pins_each_field_through_preview_registration_and_refill(self):
        import live
        from capacity import ProviderWindow
        from ledger import snapshot
        flags=['--auto-workers','--width','1']
        with patch.object(frontier,'effective_workers',side_effect=[4,4]) as detect,patch('cli.display') as out,\
                patch('live.session.unlock'),patch('live.session.close'),patch('engine.probe_provider'),\
                patch('live.Station') as station,patch('builtins.print'),patch('refill.git',side_effect=self.git):
            self.assertEqual(cli.main(['frontier','--auto','--groups','2',*flags]),0)
            preview=out.call_args.args[0]
            self.assertEqual(preview['field_workers'],4)
            self.assertEqual(preview['names'],frontier.autonomous(groups=2,width=1,workers=4)['names'])
            self.assertFalse(self.registry.pending())
            station.return_value.cache=None
            station.return_value.run.return_value=dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(live.main(['--auto','2','--refill','1',*flags]),0)
            call=station.return_value.run.call_args
            self.assertEqual(call.args[0],preview['names'])
            pipeline=call.kwargs['router']
            self.assertEqual(len(preview['fields']),2)
            flow=Flow(self.db,preview['fields'][0],self.rev,frontier.BASE,{'measure':Action(lambda _:Result({}))},
                      window=ProviderWindow(self.db.parent))
            flow.add([Spec('first','measure'),Spec('last','measure')])
            flow.finish(flow.claim(),Result({}))
            added,errors=pipeline.run(self.registry,preview['names'],self.registry.blocked(),
                                      discover=False,local_only=False)
            self.assertFalse(errors)
            extra,review=added
            self.assertEqual(pipeline.reports[-1]['field_workers'],4)
            self.assertEqual(detect.call_count,2)
        for field in [*preview['fields'],extra]:
            self.assertEqual(self.registry.load(field).workers,4)
        with snapshot(self.db) as connection:
            for name in [*preview['reviews'],review]:
                self.assertIsNone(self.registry.registered(connection,name).workers)

    def test_auto_selection_preserves_width_and_worker_bounds(self):
        for flags in (['--auto-workers','--width','0'],['--workers','0'],['--workers',str(LIMIT+1)]):
            with self.subTest(flags=flags),patch('cli.display'),self.assertRaises(ValueError):
                cli.main(['frontier','--auto',*flags])
        self.assertFalse(self.registry.pending())

    def test_auto_workers_resumes_only_matching_fields_but_keeps_due_reviews(self):
        original=frontier.autonomous(groups=1,topics=['M1-SAVE'],apply=True)
        field,=original['fields']
        args=['frontier','--auto','--auto-workers','--auto-width','--topic','M1-SAVE']
        with patch.object(frontier,'effective_workers',side_effect=[4,5,4]),patch('cli.display') as out:
            self.assertEqual(cli.main(args),0)
            self.assertFalse(out.call_args.args[0]['names'])
            self.assertEqual(out.call_args.args[0]['reserved'],{'M1-SAVE':[field]})
            self.assertEqual(cli.main(args),0)
            self.assertEqual(out.call_args.args[0]['resuming'],[field])
            self.assertIsNone(self.registry.load(field).workers)
            self.finish_field(field)
            self.assertEqual(cli.main(args),0)
            self.assertEqual(out.call_args.args[0]['names'],original['reviews'])

    def test_local_ready_only_deferred_is_visible_without_registration_or_provider(self):
        import json,live
        self.rows.append(dict(self.rows[0],id='M3-PICKER'))
        flags=['--local-ready','--auto-width','--topic','M3-PICKER','--triage','--propose']
        # Even a proposal-enabled topic must not leave refill waiting for a checkout it will never open.
        with patch('sys.platform','linux'),patch('proposals.ready',return_value={'M3-PICKER'}),\
                patch('cli.display') as out,patch('live.session.unlock') as unlock,\
                patch('builtins.print') as output,patch.object(frontier,'exclusive') as lock:
            self.assertEqual(cli.main(['frontier','--auto',*flags]),0)
            preview=out.call_args.args[0]
            self.assertFalse(preview['names'] or preview['remaining'] or preview['unregistered'])
            self.assertNotIn('proposals_deferred',preview)
            self.assertEqual(preview['auto_width'],dict(target=None,groups=0))
            self.assertEqual(preview['deferred_tools'][0]['topic'],'M3-PICKER')
            self.assertEqual(live.main(['--auto','1',*flags]),2)
            self.assertEqual(json.loads(output.call_args.args[1])['deferred_tools'],preview['deferred_tools'])
            lock.assert_not_called()
            unlock.assert_not_called()
        self.assertFalse(self.registry.pending())

    def test_local_ready_rechecks_before_writing_and_keeps_eligible_topics(self):
        self.rows[:]=[dict(self.rows[0],id='M3-PICKER',risk=6),self.rows[0]]
        opts=dict(width='auto',groups=2,workers=LIMIT,local_ready=True)
        reserve=frontier.reserve
        with patch('sys.platform','darwin'),patch('shutil.which',return_value='xcrun') as tool:
            preview=frontier.autonomous(**opts)
            self.assertEqual(preview['batches'][0]['topics'],['M3-PICKER','M1-SAVE'])
            def lose_tool(*args,**kw):
                tool.return_value=None
                return reserve(*args,**kw)
            with patch.object(frontier,'reserve',side_effect=lose_tool):
                run=frontier.autonomous(**opts,apply=True)
        self.assertEqual(run['deferred_tools'][0]['topic'],'M3-PICKER')
        self.assertEqual(run['batches'][0]['topics'],['M1-SAVE'])
        self.assertEqual(run['auto_width'],dict(target=100,groups=1))
        self.assertEqual(self.registry.pending(),run['fields'])
        self.assertEqual(list(self.registry.blocked()),run['reviews'])
        self.assertFalse(set(run['added']).intersection(preview['names']))

    def test_local_ready_repeated_tool_changes_abort_without_partial_declarations(self):
        self.rows.insert(0,dict(self.rows[0],id='M3-PICKER',risk=6))
        with patch('sys.platform','darwin'),patch('shutil.which',side_effect=['xcrun',None]*2),\
                self.assertRaisesRegex(Halt,'M3-PICKER.*ios_picker.*xcrun'):
            self.auto(3,local_ready=True,apply=True)
        self.assertFalse(self.registry.pending() or self.registry.blocked())

    def test_local_ready_never_splits_an_existing_pair_or_changes_its_observer(self):
        self.rows[:]=[self.rows[0],dict(self.rows[0],id='M3-PICKER')]
        self.enterContext(patch('proposals.catalog',return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base',return_value='a'*40))
        opts=dict(width=100,groups=2,workers=LIMIT,propose=True,apply=True)
        with patch('sys.platform','linux'):
            original=frontier.autonomous(**opts)
            self.assertEqual(original['batches'][0]['topics'],['M1-SAVE','M3-PICKER'])
            resumed=frontier.autonomous(**opts,local_ready=True)
            self.assertEqual(resumed['names'],original['names'])
            self.assertEqual(resumed['proposals'],dict(original['proposals'],resuming=True))
            self.assertFalse(resumed['added'] or resumed.get('deferred_tools'))
            self.finish_field(original['fields'][0])
            review=self.auto(1,local_ready=True,apply=True)
            self.assertEqual(review['names'],original['reviews'])
            self.assertFalse(review['added'] or review.get('deferred_tools'))

    def test_local_ready_refill_distinguishes_disk_limits_and_tool_deferral(self):
        from capacity import ProviderWindow
        from refill import Pipeline
        from routing import Routing
        self.rows[:]=[dict(self.rows[0],id='M3-PICKER',risk=6),self.rows[0],self.rows[1]]
        free=(frontier.HEADROOM_MIB+2*frontier.CHECKOUT_MIB)*frontier.MIB
        with patch('sys.platform','linux'),patch('refill.git',side_effect=self.git),\
                patch.object(frontier,'workspace_space',return_value=free-1) as space:
            first=self.auto(1,local_ready=True,apply=True)
            self.assertEqual(first['batches'][0]['topics'],['M1-CI'])
            names=list(first['names'])
            pipeline=Pipeline(Routing(),2,'auto',[],first,workers=LIMIT,automatic=True,local_ready=True)
            def progress(name):
                flow=Flow(self.db,name,self.rev,frontier.BASE,{'measure':Action(lambda _:Result({}))},
                          window=ProviderWindow(self.db.parent))
                flow.add([Spec('first','measure'),Spec('last','measure')])
                flow.finish(flow.claim(),Result({}))
            def tick():
                return pipeline.run(self.registry,names,self.registry.blocked(),discover=False,local_only=False)
            progress(first['fields'][0])
            self.assertEqual(tick(),((),{}))
            self.assertEqual(pipeline.status,'storage')
            space.return_value=free
            (field,review),errors=tick()
            self.assertFalse(errors)
            self.assertEqual(self.registry.load(field).topics,['M1-SAVE'])
            names.extend([field,review])
            progress(field)
            self.assertEqual(tick(),((),{}))
            self.assertEqual((pipeline.status,pipeline.remaining),('deferred-tools',0))
            self.assertEqual([r['deferred_tools'] for r in pipeline.reports],[first['deferred_tools']]*3)
            self.assertEqual(len(self.registry.blocked()),2)

    def test_auto_prefers_due_reviews_then_interrupted_fields_then_new_pairs(self):
        first = self.pick()
        self.finish_field(first['fields'][0])
        second = self.pick()
        before = self.registry.pending()
        preview = self.auto()
        self.assertEqual(self.registry.pending(), before)
        self.assertEqual(preview['added'], [])
        self.assertEqual(preview['pending_reviews'], first['reviews'])
        self.assertEqual(preview['resuming'], second['fields'])
        self.assertEqual(len(preview['batches']), 1)
        self.assertEqual(self.auto(1, apply=True)['names'], first['reviews'])
        self.assertEqual(self.registry.pending(), before)
        chosen = self.auto(apply=True)
        self.assertEqual(len(chosen['added']), 2)
        self.assertEqual(chosen['names'], first['reviews'] + second['added'] + chosen['added'])
        self.assertEqual(chosen['names'], preview['names'])
        self.assertEqual(self.auto(apply=True)['added'], [])

    def test_auto_cold_review_and_new_field_share_one_space_budget(self):
        first = self.pick()
        self.finish_field(first['fields'][0])
        free = frontier.MIB * (frontier.HEADROOM_MIB + frontier.CHECKOUT_MIB)
        with patch.object(frontier, 'workspace_space', return_value=free):
            for apply in (False, True):
                selected = self.auto(apply=apply)
                self.assertEqual(selected['names'], first['reviews'])
                self.assertEqual(len(selected['remaining']), 2)
                self.assertEqual(selected['capacity']['reserved'], 1)
            self.assertEqual(self.registry.pending(), first['reviews'])
            with patch.object(frontier, 'installed', return_value=True):
                self.assertEqual(len(self.auto()['names']), 3)

    def test_cargo_first_previews_only_admitted_proposals_and_rechecks_under_lock(self):
        self.rows.append(dict(self.rows[0],id='M2-SESSIONS'))
        self.rows.append(dict(self.rows[0],id='M3-PICKER'))
        self.enterContext(patch('proposals.catalog',return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base',return_value='a'*40))
        topics=['M1-SAVE','M2-SESSIONS','M3-PICKER']
        flags=['--auto-width','--cargo-first','--local-ready','--propose','--groups','2']
        with patch('sys.platform','linux'),patch('cli.display') as out,\
                patch.object(frontier,'workspace_space',return_value=3008*frontier.MIB) as free:
            cli.main(['frontier','--auto',*flags,*(x for t in topics for x in ('--topic',t))])
            preview=out.call_args.args[0]
            self.assertFalse(self.registry.pending())
            self.assertTrue(preview['batches'][0]['cargo_first'])
            self.assertEqual(preview['proposals']['topics'],['M2-SESSIONS'])
            self.assertEqual(preview['remaining'],['M1-SAVE'])
            self.assertEqual(preview['deferred_tools'][0]['topic'],'M3-PICKER')
            opts=dict(groups=2,width='auto',topics=topics,cargo_first=True,local_ready=True,propose=True)
            self.assertEqual(frontier.autonomous(**opts),preview)
            reserve=frontier.reserve
            def shrink(*args,**kwargs):
                free.return_value-=1
                return reserve(*args,**kwargs)
            with patch.object(frontier,'reserve',side_effect=shrink):
                run=frontier.autonomous(**opts,apply=True)
            self.assertEqual(run['remaining'],['M2-SESSIONS'])
            self.assertEqual(run['proposals']['topics'],['M1-SAVE'])
            self.assertEqual(run['batches'][0]['topics'],['M1-SAVE'])
            self.assertNotIn('cargo_first',run['batches'][0])
            self.assertFalse(set(preview['names']) & set(run['added']))

    def test_cargo_first_resumes_a_pair_then_refills_cargo_and_plain_without_duplicates(self):
        from capacity import ProviderWindow
        from refill import Pipeline
        from routing import Routing
        original=self.pick()
        self.rows.append(dict(self.rows[0],id='M2-SESSIONS'))
        with patch.object(frontier,'workspace_space',return_value=3520*frontier.MIB) as free,\
                patch('refill.git',side_effect=self.git):
            first=self.auto(1,cargo_first=True,apply=True)
            self.assertEqual(first['resuming'],original['fields'])
            self.assertFalse(first['batches'] or first['added'])
            self.assertEqual(first['remaining'],self.auto(1)['remaining'])
            names=list(first['names'])
            pipeline=Pipeline(Routing(),2,'auto',[],first,workers=LIMIT,automatic=True,cargo_first=True)
            def tick():
                return pipeline.run(self.registry,names,self.registry.blocked(),discover=False,local_only=False)
            def start(field):
                flow=Flow(self.db,field,self.rev,frontier.BASE,{'measure':Action(lambda _:Result({}))},
                          window=ProviderWindow(self.db.parent))
                flow.add([Spec('first','measure'),Spec('last','measure')])
                flow.finish(flow.claim(),Result({}))
                return flow
            prior=start(first['fields'][0])
            (cold,review),errors=tick()
            self.assertFalse(errors)
            self.assertTrue(pipeline.reports[-1]['cargo_first'])
            self.assertEqual(self.registry.load(cold).topics,['M2-SESSIONS'])
            names.extend([cold,review])
            current=start(cold)
            self.assertEqual(tick(),((),{}))
            self.assertEqual(pipeline.status,'storage')
            self.assertEqual(pipeline.remaining,1)
            for flow in (prior,current):flow.finish(flow.claim(),Result({}))
            free.return_value=2578*frontier.MIB
            with patch.object(frontier,'installed',return_value=True):
                (plain,check),errors=tick()
            self.assertFalse(errors)
            self.assertNotIn('cargo_first',pipeline.reports[-1])
            self.assertEqual(self.registry.load(plain).topics,['M1-INSTALL','M1-SAVE'])
            self.assertEqual(self.registry.blocked()[check],{plain:'pending'})
            self.assertEqual(pipeline.remaining,0)
            self.assertEqual(len(set([*names,plain,check])),6)

    def test_auto_passes_a_cold_rust_group_only_while_short_of_space(self):
        self.rows.append(dict(self.rows[0], id='M5-CATALOG', unlocks=['next']))
        plain = frontier.CHECKOUT_MIB
        rust = frontier.checkout_mib(['M5-CATALOG'])
        free = frontier.MIB * (frontier.HEADROOM_MIB + plain)
        with patch.object(frontier, 'workspace_space', return_value=free) as space:
            self.assertFalse(self.auto(1, topics=['M5-CATALOG'], apply=True)['names'])
            preview = self.auto(1)
            self.assertEqual([b['topics'] for b in preview['batches']], [['M1-CI']])
            self.assertFalse(self.registry.pending())
            reserve = frontier.reserve
            def lose_space(*args, **kwargs):
                space.return_value -= 1
                return reserve(*args, **kwargs)
            with patch.object(frontier, 'reserve', side_effect=lose_space):
                self.assertFalse(self.auto(1, apply=True)['names'])
            self.assertFalse(self.registry.pending())
            space.return_value = free
            first = self.auto(1, apply=True)
            self.assertEqual(first['added'], preview['names'])
            self.assertEqual(first['remaining'], ['M5-CATALOG','M1-INSTALL','M1-SAVE'])
            self.assertFalse(self.auto(1, attached=first['names'])['names'])
            # Keep the first cold reservation and never spend a third group.
            space.return_value += 2 * plain * frontier.MIB
            self.assertEqual([b['topics'] for b in self.auto(2, attached=first['names'])['batches']],
                             [['M1-INSTALL'], ['M1-SAVE']])
            space.return_value = free + rust * frontier.MIB
            second = self.auto(1, attached=first['names'], apply=True)
            self.assertEqual(second['capacity']['reserved_mib'], plain)
            self.assertEqual([b['topics'] for b in second['batches']], [['M5-CATALOG']])
            self.assertEqual(second['remaining'], ['M1-INSTALL','M1-SAVE'])
            self.assertTrue(set(first['names']).isdisjoint(second['names']))
            self.assertCountEqual(self.registry.pending(), first['fields'] + second['fields'])

    def test_refill_wakes_when_the_first_affordable_group_fits(self):
        from refill import Pipeline
        from routing import Routing
        first = self.auto(1, topics=['M1-SAVE'], apply=True)
        self.finish_field(first['fields'][0])
        due = self.auto(1, apply=True)
        review, = due['names']
        pool = Flow(self.db, review, self.rev, frontier.BASE, {'assess': Action(lambda _: Result({}))})
        pool.add([Spec('read', 'assess')])
        pool.run()
        self.rows.append(dict(self.rows[0], id='M5-CATALOG', unlocks=['next']))
        router = Pipeline(Routing(), 1, 1, [], due, workers=LIMIT, automatic=True)
        free = frontier.MIB * (frontier.HEADROOM_MIB + frontier.CHECKOUT_MIB)
        def tick():
            return router.run(self.registry, due['names'], {}, discover=False, local_only=False)
        with patch('refill.git', side_effect=self.git), patch.object(frontier, 'workspace_space', return_value=free-1) as space:
            self.assertEqual(tick(), ((), {}))
            self.assertEqual((router.status, router.remaining), ('storage', 1))
            before = router.stamp(self.registry, due['names'], {})
            self.assertEqual(tick(), ((), {}))
            self.assertEqual(len(router.reports), 1)
            space.return_value += 1
            self.assertNotEqual(router.stamp(self.registry, due['names'], {}), before)
            (field, assessment), errors = tick()
            self.assertFalse(errors)
            self.assertEqual(self.registry.load(field).topics, ['M1-CI'])
            self.assertEqual(self.registry.blocked()[assessment], {field: 'pending'})
            self.assertEqual((router.status, router.remaining), ('limit', 0))
            self.assertEqual(tick(), ((), {}))
            self.assertEqual(len(router.reports), 2)

    def test_refill_skips_attached_due_review_and_interrupted_pair(self):
        first = self.pick()
        self.finish_field(first['fields'][0])
        second = self.pick()
        attached = first['reviews'] + second['added']
        before = self.registry.pending()
        preview = self.auto(1, attached=attached)
        self.assertEqual(self.registry.pending(), before)
        self.assertFalse(preview['pending_reviews'] or preview['resuming'])
        self.assertEqual(len(preview['batches']), 1)
        self.assertTrue(set(preview['names']).isdisjoint(attached))
        third = self.auto(1, attached=attached, apply=True)
        self.assertEqual(third['added'], preview['names'])
        self.assertFalse(self.auto(1, attached=attached + third['names'], apply=True)['names'])

    def test_live_refill_runs_three_pairs_once_from_a_review_only_start(self):
        from refill import Pipeline
        from routing import Routing
        from station import Station

        existing = self.pick()
        self.finish_field(existing['fields'][0])
        first = self.auto(1, apply=True)
        self.assertEqual(first['names'], existing['reviews'])
        router = Pipeline(Routing(), 2, 1, [], first, workers=LIMIT, automatic=True)
        built = []

        def build(plan):
            built.append(plan.name)
            actions = {'measure': Action(lambda _: Result({})), 'assess': Action(lambda _: Result({})),
                       'aggregate': Action(lambda _: Result(dict(failed=[], skipped=[])))}
            flow = Flow(self.db, plan.name, self.rev, plan.base, actions)
            jobs = [Spec('read', 'assess')] if plan.mode == 'assess' else [
                Spec('test', 'measure'), Spec('summary', 'aggregate', after=('test',))]
            flow.add(jobs)
            return flow, None

        with patch('refill.git', side_effect=self.git):
            result = Station(self.registry, build).run(first['names'], router=router, seconds=20)
        self.assertTrue(result['finished'], result)
        self.assertEqual(router.remaining, 0)
        declared = first['names'] + [n for report in router.reports for n in report['names']]
        self.assertEqual(len(declared), 5)
        self.assertCountEqual(built, declared)
        self.assertEqual(len(set(built)), len(built))
        self.assertFalse(self.registry.pending())
        self.assertFalse(self.registry.blocked())

    def test_refill_preserves_space_for_attached_review_checkout(self):
        first = self.pick()
        self.finish_field(first['fields'][0])
        free = frontier.MIB * (frontier.HEADROOM_MIB + frontier.CHECKOUT_MIB)
        with patch.object(frontier, 'workspace_space', return_value=free):
            for apply in (False, True):
                selected = self.auto(1, attached=first['reviews'], apply=apply)
                self.assertFalse(selected['names'])
                self.assertTrue(selected['remaining'])
                self.assertEqual(selected['capacity']['reserved'], 1)

    def test_auto_refill_uses_last_group_for_ready_review_before_fully_leased_peer(self):
        from capacity import ProviderWindow
        from field_suite import select
        from refill import Pipeline
        from routing import Routing
        self.rows[:] = [dict(self.rows[0], id=k) for k in ('M1-CJK', 'M1-IMAGE-CACHE', 'M1-INSTALL')]
        start = self.auto(1, topics=['M1-INSTALL'], apply=True)
        self.finish_field(start['fields'][0])
        initial = self.auto(1, propose=True, apply=True)
        pairs = self.auto(2, attached=initial['names'], apply=True)
        for field in pairs['fields']:
            self.finish_field(field)
        first, second = pairs['reviews']
        warm = set(pairs['fields'])
        self.enterContext(patch.object(frontier, 'installed', side_effect=lambda _, name: name in warm))
        window = ProviderWindow(self.db.parent)
        def review(name):
            actions = {'assess': Action(lambda _: Result({}), children=('refute',)),
                       'refute': Action(lambda _: Result({}))}
            flow = Flow(self.db, name, self.rev, frontier.BASE, actions, window=window)
            flow.add([Spec(k, 'assess', {'case': k}) for k in select(self.registry.load(name).topics)])
            return flow
        review(initial['names'][0]).run()
        owner, ready = review(first), review(second)
        before = self.registry.pending()
        self.assertEqual(before, [first, second])
        lease = owner.claim()
        self.assertEqual(set(owner.states().values()), {'running'})
        self.assertEqual(set(ready.states().values()), {'ready'})
        self.assertEqual(frontier.pending_reviews(groups=1)['reviews'], [first])
        self.assertEqual(self.auto(1, topics=['M1-CJK'])['names'], [first])
        self.assertEqual(self.auto(1, attached=[second])['names'], [first])
        self.assertEqual(self.auto(1, propose=True)['names'], [second])
        warm.remove(pairs['fields'][1])
        with patch.object(frontier, 'workspace_space', return_value=0):
            cold = self.auto(1)
            self.assertEqual(cold['names'], [first])
            self.assertEqual(cold['deferred_space'], [second])
        warm.add(pairs['fields'][1])
        # The first review becomes actionable again when it asks for a challenge.
        self.assertTrue(owner.finish(lease, Result({}, children=[Spec('check', 'refute')])))
        self.assertEqual(self.auto(1)['names'], [first])
        challenge = owner.claim()
        self.assertEqual(set(owner.states().values()), {'waiting', 'running'})
        router = Pipeline(Routing(), 1, 1, [], initial, workers=LIMIT, automatic=True, propose=True)
        with patch('refill.git', side_effect=self.git):
            def tick():
                return router.run(self.registry, initial['names'], {}, discover=False, local_only=False)
            self.assertEqual(tick(), ((second,), {}))
            self.assertEqual(tick(), ((), {}))
        self.assertEqual((router.status, router.remaining), ('limit', 0))
        self.assertEqual(router.reports[0]['added'], [])
        self.assertEqual(self.registry.pending(), before)
        self.assertTrue(owner.current(challenge[0].key, challenge[-1]))
        # Selection grants no leases. The existing group still owns its slot.
        busy = Flow(self.db, 'other', self.rev, frontier.BASE,
                    {'busy': Action(lambda _: Result({}))}, window=window)
        busy.add([Spec(f'work-{i}', 'busy') for i in range(LIMIT)])
        held = busy.claim_many(LIMIT)
        self.assertEqual(len(held), LIMIT-1)
        self.assertIsNone(ready.claim())
        self.assertTrue(busy.finish(held[0], Result({})))
        ready.run()
        self.assertEqual(self.auto(1)['names'], [first])

    def test_auto_keeps_order_for_partial_or_expired_review_leases(self):
        from capacity import ProviderWindow
        from field_suite import select
        pairs = self.auto(2, apply=True)
        for field in pairs['fields']:
            self.finish_field(field)
        first, second = pairs['reviews']
        pool = Flow(self.db, first, self.rev, frontier.BASE,
                    {'assess': Action(lambda _: Result({}))}, window=ProviderWindow(self.db.parent))
        cases = select(self.registry.load(first).topics)
        pool.add([Spec(k, 'assess', {'case': k}) for k in cases])
        lease = pool.claim()
        self.assertEqual(set(pool.states().values()), {'ready', 'running'})
        self.assertEqual(self.auto(1)['names'], [first])
        pool.claim_many(LIMIT)
        self.assertEqual(set(pool.states().values()), {'running'})
        self.assertEqual(self.auto(2)['names'], [second, first])
        for until in (0, None):
            with pool.transaction() as c:
                c.execute('UPDATE job SET until_time=? WHERE id=?', (until, lease[0].key))
            self.assertEqual(self.auto(2)['names'], [first, second])
            self.assertEqual(set(pool.states().values()), {'running'})

    def test_large_detached_review_can_reconnect_without_opening_another_group(self):
        from capacity import ProviderWindow
        from field_suite import select
        from refill import Pipeline
        from routing import Routing
        from time import time
        subjects = ['M1-SAVE', 'M4-SOURCE', 'M2-BOOT', 'M1-CFG', 'M1-RUNE']
        scope = ['M1-CJK', 'M1-CI', *subjects]
        self.rows[:] = [dict(self.rows[0], id=key) for key in scope]
        start = self.auto(1, apply=True, topics=['M1-CJK'])
        queued = frontier.autonomous(groups=1, width=100, workers=LIMIT, topics=subjects, apply=True)
        for batch in (start, queued):
            self.finish_field(batch['fields'][0])
        initial = self.auto(1, apply=True, topics=scope)
        current, = initial['pending_reviews']
        review, = queued['reviews']
        window = ProviderWindow(self.db.parent)
        def pool(name, cases):
            actions = {'assess': Action(lambda _: Result({}))}
            flow = Flow(self.db, name, self.rev, frontier.BASE, actions, window=window)
            flow.add([Spec(key, 'assess', {'case': key}) for key in cases])
            return flow
        pool(current, select(['M1-CJK'])).run()
        cases = select(subjects)
        self.assertGreater(len(cases), LIMIT + LIMIT//2)
        pending = pool(review, cases)
        def pipeline(topics):
            return Pipeline(Routing(), 1, 1, topics, initial, workers=LIMIT, automatic=True, propose=True)
        router = pipeline(scope)
        def tick(active=router):
            return active.run(self.registry, [current], {}, discover=False, local_only=False)
        self.enterContext(patch('refill.git', side_effect=self.git))
        before = self.registry.pending()
        # A missing topic excludes this whole review. The unrelated M1-CI
        # must not be created in its place while the model queue is full.
        self.assertEqual(tick(pipeline(scope[:-1])), ((), {}))
        self.assertEqual(self.registry.pending(), before)
        with patch.object(frontier, 'workspace_space', return_value=0):
            self.assertEqual(tick(), ((), {}))
        other = pool('other', ['active'])
        self.assertEqual(tick(), ((), {}))
        lease = other.claim()
        self.assertEqual(tick(), ((), {}))
        self.assertTrue(other.current(lease[0].key, lease[-1]))
        other.finish(lease, Result({}))
        def competing_offer(**options):
            self.assertFalse(options['apply'])
            result = frontier.autonomous(**options)
            with pending.transaction() as c:
                c.execute("INSERT INTO flow_offer SELECT id,'[]',1,? FROM flow_node WHERE run=? LIMIT 1",
                          (time()+60, review))
            return result
        with patch('refill.autonomous', side_effect=competing_offer):
            self.assertEqual(tick(), ((), {}))
        self.assertEqual(tick(), ((), {}))
        self.assertEqual((router.status, router.remaining), ('enough', 1))
        with pending.transaction() as c:
            c.execute('UPDATE flow_offer SET expires=0')
        self.assertEqual(tick(), ((review,), {}))
        self.assertEqual((router.status, router.remaining), ('limit', 0))
        self.assertEqual(router.reports[-1]['added'], [])
        self.assertEqual(self.registry.pending(), before)
        self.assertEqual(tick(), ((), {}))

    def test_auto_rechecks_revision_and_does_not_expand_topic_or_resume_a_pause(self):
        first = self.pick()
        field = first['fields'][0]
        only = self.registry.load(field).topics
        flow = Flow(self.db, field, self.rev, frontier.BASE, {'start':Action(lambda _:Result({}))})
        flow.add([Spec('start','start')])
        flow.pause()
        self.assertEqual(self.auto(apply=True, topics=only)['names'], [])
        self.assertNotIn(field, self.auto()['names'])
        with self.assertRaises(Halt):
            self.auto(apply=True, revision='c'*40)
        self.assertFalse(self.registry.pending())

    def test_auto_preview_cli_does_not_mutate_or_launch(self):
        with patch('cli.display') as output, patch('cli.Station') as station:
            self.assertEqual(cli.main(['frontier','--auto','--groups','2','--width','1',
                                      '--workers',str(LIMIT)]), 0)
            self.assertEqual(len(output.call_args.args[0]['names']), 4)
        self.assertEqual(self.registry.pending(), [])
        station.assert_not_called()

    def width_fixture(self):
        cases={(t,i):(t,'python','test.py') for t,n in
               [('M1-CI',54),('M1-INSTALL',47),('M1-SAVE',6)] for i in range(n)}
        choose=frontier.choose
        self.enterContext(patch.object(frontier,'choose',side_effect=lambda *a,**kw:choose(*a,**kw,cases=cases)))
        self.enterContext(patch('proposals.catalog',return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base',return_value='a'*40))
        free=(frontier.HEADROOM_MIB+2*frontier.CHECKOUT_MIB)*frontier.MIB
        return self.enterContext(patch.object(frontier,'workspace_space',return_value=free))

    def test_auto_width_preview_matches_registration_without_extra_checkouts(self):
        self.width_fixture()
        argv=['frontier','--auto','--auto-width','--propose','--groups','3','--workers',str(LIMIT)]
        with patch('cli.display') as out,patch.object(frontier,'reserve') as reserve,patch('cli.Station') as station,\
             patch.object(frontier,'make',wraps=frontier.make) as plan,patch.object(frontier,'exclusive') as lock:
            manual=frontier.autonomous(width=54,groups=3,workers=LIMIT,propose=True)
            checks=plan.call_args_list
            plan.reset_mock()
            self.blobs.reset_mock()
            self.assertEqual(cli.main(argv),0)
            preview=out.call_args.args[0]
            reserve.assert_not_called()
            station.assert_not_called()
            lock.assert_not_called()
            self.assertEqual(preview['names'],manual['names'])
            self.assertEqual(plan.call_args_list,checks)
        self.assertEqual(self.registry.pending(),[])
        self.assertEqual(preview['auto_width'],dict(target=54,groups=2))
        self.assertEqual(preview['proposals']['topics'],['M1-SAVE'])
        self.assertEqual(self.blobs.call_count,1)
        opts=dict(width='auto',groups=3,workers=LIMIT,propose=True)
        run=frontier.autonomous(**opts,apply=True)
        self.assertEqual(run['names'],preview['names'])
        self.assertEqual(run['auto_width'],preview['auto_width'])
        self.assertEqual(self.blobs.call_count,2)
        # A later selection retains the two declared pairs and their observer.
        again=frontier.autonomous(**opts,apply=True)
        self.assertEqual(again['names'],run['names'])
        self.assertFalse(again['added'])
        self.assertEqual(again['auto_width'],dict(target=None,groups=0))
        self.assertEqual(again['proposals']['field'],run['proposals']['field'])
        self.assertEqual(len(self.registry.blocked()),2)

    def test_auto_width_rechecks_space_and_recomputes_the_one_group_refill(self):
        from capacity import ProviderWindow
        from refill import Pipeline
        from routing import Routing
        space=self.width_fixture()
        reserve=frontier.reserve
        def lose_space(*args,**kw):
            space.return_value-=1
            return reserve(*args,**kw)
        opts=dict(width='auto',groups=3,workers=LIMIT,propose=True)
        with patch.object(frontier,'reserve',side_effect=lose_space):
            first=frontier.autonomous(**opts,apply=True)
        self.assertEqual(first['auto_width'],dict(target=54,groups=1))
        self.assertNotIn('proposals',first)
        def progress(name):
            pool=Flow(self.db,name,self.rev,frontier.BASE,{'measure':Action(lambda _:Result({}))},
                      window=ProviderWindow(self.db.parent))
            pool.add([Spec('first','measure'),Spec('last','measure')])
            pool.finish(pool.claim(),Result({}))
        field,=first['fields']
        progress(field)
        names=list(first['names'])
        pipeline=Pipeline(Routing(),2,'auto',[],first,workers=LIMIT,automatic=True,propose=True)
        def tick():
            return pipeline.run(self.registry,names,self.registry.blocked(),discover=False,local_only=False)
        with patch('refill.git',side_effect=self.git):
            self.assertEqual(tick(),((),{}))
            self.assertEqual(pipeline.status,'storage')
            space.return_value+=1
            (other,review),errors=tick()
            self.assertFalse(errors)
            self.assertEqual(pipeline.reports[-1]['auto_width'],dict(target=100,groups=1))
            self.assertEqual(self.registry.load(other).topics,['M1-INSTALL','M1-SAVE'])
            self.assertEqual(self.registry.blocked()[review],{other:'pending'})
            names.extend((other,review))
            progress(other)
            with patch.object(frontier,'installed',side_effect=lambda _,name:name==other):
                (proposal,),errors=tick()
                self.assertFalse(errors)
                self.assertEqual(self.registry.load(proposal).observation,other)
            with patch.object(frontier,'installed',side_effect=lambda _,name:name==field):
                waiting=frontier.autonomous(**opts,attached=names)
                self.assertIn('proposals_deferred',waiting)
                self.assertFalse(waiting['names'])
            self.assertEqual(self.registry.blocked()[review],{other:'pending'})
            self.assertEqual(tick(),((),{}))

    def add_unregistered(self):
        self.rows[:] = [self.rows[0], dict(self.rows[0], id='M0-ONE'),
                        dict(self.rows[0], id='M0-TWO'),
                        dict(self.rows[0], id='M0-WAIT', ready='dependencies')]
        self.enterContext(patch('catalog_routes.catalog', return_value=self.rows))
        self.enterContext(patch('catalog_routes.architecture_base', return_value='a'*40))

    def oversized_board_case(self):
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        self.sizes['apps/foundation/board-document.ts'] = 30000
        return dict(topic='M1-SAVE', case='ts.board-document', bytes=30001, limit=30000)

    def test_one_oversized_case_excludes_its_whole_topic_without_rebinding_a_resume(self):
        self.rows[:] = [dict(self.rows[0], id=t) for t in ('M1-SAVE', 'M1-SHELL')]
        issue = self.oversized_board_case()
        preview = self.auto(3, propose=True)
        self.assertFalse(self.registry.pending())
        self.assertEqual(preview['proposals']['topics'], ['M1-SHELL'])
        self.assertEqual(preview['proposals_oversize'], [issue])
        run = self.auto(3, propose=True, apply=True)
        self.assertEqual(run['names'], preview['names'])
        self.assertEqual(run['proposals_oversize'], [issue])
        name = run['proposals']['name']
        self.assertEqual(self.registry.load(name).topics, ['M1-SHELL'])
        self.blobs.reset_mock()
        again = self.auto(3, propose=True, apply=True)
        self.assertEqual(again['proposals'], dict(run['proposals'], resuming=True))
        self.assertEqual(again['proposed'], {name: ['M1-SHELL']})
        self.assertFalse(again['added'])
        self.blobs.assert_not_called()

    def test_invalid_blob_blocks_registration_instead_of_omitting_a_topic(self):
        self.rows[:] = [dict(self.rows[0], id=t) for t in ('M1-SAVE', 'M1-SHELL')]
        self.auto(2, apply=True)
        before = self.registry.pending()
        self.blobs.side_effect = Halt('missing proposal source')
        with self.assertRaisesRegex(Halt, 'missing proposal source'):
            self.auto(3, propose=True, apply=True)
        self.assertEqual(self.registry.pending(), before)

    def test_oversize_alone_leaves_the_slot_for_triage_including_refill(self):
        from capacity import ProviderWindow
        from refill import Pipeline
        from routing import Routing
        self.add_unregistered()
        issue = self.oversized_board_case()
        opts = dict(propose=True, triage=True)
        preview = self.auto(2, **opts)
        self.assertNotIn('proposals', preview)
        self.assertEqual(preview['proposals_oversize'], [issue])
        self.assertIn('triage', preview)
        initial = self.auto(1, apply=True, **opts)
        field, = initial['fields']
        flow = Flow(self.db, field, self.rev, frontier.BASE,
                    {'measure': Action(lambda _: Result({}))}, window=ProviderWindow(self.db.parent))
        flow.add([Spec('one', 'measure'), Spec('two', 'measure')])
        flow.finish(flow.claim(), Result({}))
        with patch.object(frontier, 'installed', return_value=True), patch('refill.git', side_effect=self.git):
            empty = self.auto(1, propose=True, apply=True, attached=initial['names'])
            self.assertEqual(empty['proposals_oversize'], [issue])
            self.assertFalse(empty['names'] or empty['added'])
            router = Pipeline(Routing(), 1, 1, [], initial, workers=LIMIT, automatic=True, **opts)
            children, errors = router.run(self.registry, initial['names'], self.registry.blocked(),
                                          discover=False, local_only=False)
        self.assertFalse(errors)
        self.assertEqual(children, (preview['triage']['name'],))
        self.assertEqual(router.reports[-1]['added'], list(children))
        self.assertEqual(router.reports[-1]['proposals_oversize'], [issue])
        self.assertEqual((router.status, router.remaining), ('limit', 0))

    def test_auto_does_not_reserve_proposals_for_a_deferred_rust_field(self):
        self.rows[:] = [dict(self.rows[0], id=t) for t in ('M1-SAVE', 'M2-SESSIONS')]
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        need = frontier.HEADROOM_MIB + frontier.CHECKOUT_MIB + frontier.checkout_mib(['M2-SESSIONS'])
        with patch.object(frontier, 'workspace_space', return_value=need*frontier.MIB-1) as free:
            preview = self.auto(2, propose=True)
            self.assertEqual(preview['remaining'], ['M2-SESSIONS'])
            self.assertEqual(preview['proposals']['topics'], ['M1-SAVE'])
            self.assertFalse(self.registry.pending())
            first = self.auto(2, propose=True, apply=True)
            self.assertEqual(first['names'], preview['names'])
            self.assertEqual(first['added'], first['names'])
            self.assertFalse(self.auto(2, propose=True, apply=True, attached=first['names'])['names'])
            free.return_value += 1
            # A one-group refill admits the field first. A later refill may
            # observe its active checkout without registering the field again.
            later = self.auto(1, propose=True, apply=True, attached=first['names'])
            self.assertEqual(later['batches'][0]['topics'], ['M2-SESSIONS'])
            self.assertNotIn('proposals', later)
            attached = first['names'] + later['names']
            with patch.object(frontier, 'installed', side_effect=lambda _, n: n in later['fields']):
                draft = self.auto(1, propose=True, apply=True, attached=attached)
                self.assertEqual(draft['proposals']['topics'], ['M2-SESSIONS'])
                self.assertEqual(draft['proposals']['field'], later['fields'][0])
                self.assertEqual(draft['proposed'], {first['proposals']['name']: ['M1-SAVE']})
                self.assertEqual(draft['added'], [draft['proposals']['name']])
                self.assertFalse(self.auto(1, propose=True, apply=True, attached=attached+draft['names'])['names'])

    def proposal_boundary(self):
        self.rows[:] = [dict(self.rows[0], id=k, risk=5 if k=='M1-SAVE' else 4)
                        for k in ('M1-SAVE','M1-CONTEXT','M1-FIND','M1-IMAGE-CACHE','M4-UX')]
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        # A single affordable field ends with the first equally ranked topic.
        width=sum(case[0] in ('M1-SAVE','M1-CONTEXT') for case in frontier.CASES.values())
        self.enterContext(patch.object(frontier,'MAX_WIDTH',width))
        frontier.workspace_space.return_value=(frontier.HEADROOM_MIB+frontier.CHECKOUT_MIB)*frontier.MIB
        return dict(groups=2,width='auto',propose=True)

    def test_group_proposals_eliminates_a_tail_observer_without_spending_another_slot(self):
        options=self.proposal_boundary()
        regular=frontier.autonomous(**options)
        self.assertEqual(regular['proposals']['topics'],['M1-SAVE'])
        self.assertNotIn('proposal_order',regular)
        preview=frontier.autonomous(**options,group_proposals=True)
        self.assertFalse(preview['added'])
        self.assertEqual(preview['auto_width'],regular['auto_width'])
        self.assertEqual(preview['capacity'],regular['capacity'])
        self.assertEqual(preview['proposals']['topics'],['M1-FIND','M1-IMAGE-CACHE','M1-SAVE'])
        self.assertEqual(preview['batches'][0]['topics'],['M1-SAVE','M1-IMAGE-CACHE','M1-FIND'])
        self.assertEqual(preview['remaining'],['M1-CONTEXT','M4-UX'])
        self.assertEqual(preview['proposal_order'],dict(earlier=['M1-FIND','M1-IMAGE-CACHE'],later=['M1-CONTEXT']))
        result=frontier.autonomous(**options,group_proposals=True,apply=True)
        self.assertEqual(result['names'],preview['names'])
        self.assertEqual(result['added'],preview['names'])
        self.assertEqual(self.registry.load(result['fields'][0]).topics,result['proposals']['topics'])
        self.assertEqual(self.registry.load(result['proposals']['name']).observation,result['fields'][0])
        resumed=frontier.autonomous(**options,group_proposals=True,apply=True)
        self.assertNotIn('proposal_order',resumed)
        self.assertEqual(resumed['names'],result['names'])
        self.assertFalse(resumed['added'])

    def test_group_proposals_keeps_original_when_there_is_no_safe_saving(self):
        options=self.proposal_boundary()
        for delta in (dict(groups=1),dict(topics=[r['id'] for r in self.rows]),dict(attached=['existing'])):
            with self.subTest(delta=delta):
                args=options|delta
                self.assertEqual(frontier.autonomous(**args),frontier.autonomous(**args,group_proposals=True))
        for key,value in [('risk',3),('critical',1),('unlocks',['other']),('downstream',2)]:
            with self.subTest(priority=key),patch.dict(self.rows[1],{key:value}):
                self.assertEqual(frontier.autonomous(**options),frontier.autonomous(**options,group_proposals=True))
        with patch('proposals.oversize',side_effect=lambda rev,topics:
                   [dict(topic='M1-FIND')] if 'M1-FIND' in topics else []):
            self.assertEqual(frontier.autonomous(**options),frontier.autonomous(**options,group_proposals=True))
        frontier.workspace_space.return_value*=3
        self.assertEqual(frontier.autonomous(**options),frontier.autonomous(**options,group_proposals=True))

    def test_auto_requires_coverage_but_may_borrow_another_admitted_checkout(self):
        self.rows[:] = [dict(self.rows[0], id=t) for t in ('M1-CI', 'M2-SESSIONS')]
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        free = (frontier.HEADROOM_MIB + frontier.CHECKOUT_MIB)*frontier.MIB
        with patch.object(frontier, 'workspace_space', return_value=free):
            first = self.auto(2, propose=True)
            self.assertNotIn('proposals', first)
            self.assertEqual(first['remaining'], ['M2-SESSIONS'])
            self.assertEqual(first['names'], first['fields'] + first['reviews'])
        both = self.auto(3, propose=True, apply=True)
        self.assertEqual(both['proposals']['field'], first['fields'][0])
        self.assertEqual(both['proposals']['topics'], ['M2-SESSIONS'])
        self.assertEqual(self.registry.load(both['fields'][1]).topics, ['M2-SESSIONS'])
        with patch.object(frontier, 'workspace_space', return_value=free):
            resumed = self.auto(2, propose=True, apply=True)
            self.assertEqual(resumed['deferred_space'], [both['fields'][1]])
            self.assertTrue(resumed['proposals']['resuming'])
            self.assertEqual(resumed['proposals']['name'], both['proposals']['name'])
            self.assertFalse(resumed['added'])

    def test_missing_prior_receipts_cannot_reserve_proposals_or_stop_other_fields(self):
        self.rows[:] = [dict(self.rows[0], id=t) for t in ('M1-CI', 'M1-SAVE')]
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        prior = self.auto(1, apply=True, topics=['M1-SAVE'])
        # The fixture supplies aggregate status only, without any case links.
        self.finish_field(prior['fields'][0])
        with patch.object(frontier, 'installed', side_effect=lambda _, n: n in prior['fields']):
            new = self.auto(2, propose=True, apply=True, attached=prior['names'])
        self.assertNotIn('proposals', new)
        self.assertEqual(new['batches'][0]['topics'], ['M1-CI'])
        self.assertEqual(new['added'], new['fields'] + new['reviews'])

    def test_auto_spreads_new_observers_over_installed_successes_without_widening_scope(self):
        previous = self.auto(2, topics=['M1-CI', 'M1-INSTALL'], apply=True)
        for name in previous['fields']:
            self.finish_field(name)
        self.registry.put(Plan('a-failed', self.rev, topics=['M1-SHELL']))
        self.finish_field('a-failed', failed=True)
        self.add_unregistered()
        self.rows.append(dict(self.rows[0], id='M2-SESSIONS'))
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        warm = set(previous['fields'])
        self.enterContext(patch.object(frontier, 'installed', side_effect=lambda _, n: n in warm or n == 'a-failed'))
        free = (frontier.HEADROOM_MIB + frontier.CHECKOUT_MIB)*frontier.MIB
        self.enterContext(patch.object(frontier, 'workspace_space', return_value=free))
        opts = dict(propose=True, triage=True, topics=['M1-SAVE', 'M2-SESSIONS', 'M0-ONE'])
        before = self.registry.pending()
        preview = self.auto(3, **opts)
        self.assertEqual(self.registry.pending(), before)
        run = self.auto(3, apply=True, **opts)
        self.assertEqual(run['names'], preview['names'])
        self.assertEqual(len(run['fields']), 1)
        self.assertEqual(run['remaining'], ['M2-SESSIONS'])
        self.assertEqual(run['proposals']['topics'], ['M1-SAVE'])
        self.assertEqual(run['triage']['topics'], ['M0-ONE'])
        self.assertEqual({run[k]['field'] for k in ('proposals', 'triage')}, warm)
        # Once the new checkout is ready the existing declarations stay pinned.
        warm.update(run['fields'])
        resumed = self.auto(3, apply=True, **opts)
        self.assertEqual(resumed['names'], run['names'])
        self.assertFalse(resumed['added'])

    def proposal_refill(self, *, paired=True, completed=True):
        from capacity import ProviderWindow
        from live import main
        from agents import digest
        self.rows[:] = [dict(self.rows[0], id=k) for k in ('M1-CI', 'M1-FIND', 'M1-IMAGE-CACHE')]
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        self.enterContext(patch('refill.git', side_effect=self.git))
        self.tree = self.enterContext(patch('certify.check_tree'))
        self.enterContext(patch.object(frontier, 'I', self.db.parent))
        first = self.auto(1, topics=['M1-CI'], apply=True)
        old, review = first['names']
        self.old_tree = frontier.checkout_root(frontier.I)/old
        for sub in ('.','tools/node-compat'):
            (self.old_tree/sub/'node_modules').mkdir(parents=True)
            (self.old_tree/sub/'package-lock.json').write_bytes(b'{}')
        self.marker = frontier.I/'plans'/old/'npm-deps'
        self.marker.parent.mkdir(parents=True)
        self.marker.write_text(frontier.identity([self.rev,digest(b'{}'),digest(b'{}')]))
        initial = Flow(self.db, old, self.rev, frontier.BASE, {
            'measure':Action(lambda _:Result({})), 'aggregate':Action(lambda _:Result(dict(skipped=[],failed=[])))})
        initial.add([Spec('test','measure'),Spec('summary','aggregate',after=('test',))])
        initial.run()
        if completed:
            pool = Flow(self.db, review, self.rev, frontier.BASE, {'assess':Action(lambda _:Result({}))})
            pool.add([Spec('item','assess')])
            pool.run()
        args = ['--auto','4','--auto-workers','--auto-width','--propose','--triage','--refill','2']
        with patch('live.session.unlock'), patch('live.session.close'), patch('engine.probe_provider'), \
                patch('frontier.autonomous',return_value=first) as initial_pick, patch('frontier.effective_workers',return_value=LIMIT), \
                patch('live.Station') as station, patch('builtins.print'):
            station.return_value.cache = None
            station.return_value.run.return_value = dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(main(args + (['--paired-preflight'] if paired else [])),0)
            self.assertTrue(all('warming' not in c.kwargs for c in initial_pick.call_args_list))
            self.pipeline = station.return_value.run.call_args.kwargs['router']
        self.warm = {old}
        self.enterContext(patch.object(frontier,'installed',side_effect=lambda _,n:n in self.warm))
        self.attached = list(first['names'])
        field, check = self.tick_refill()
        self.attached.extend([field,check])
        self.warm.add(field)
        self.assertEqual(self.registry.load(field).topics,['M1-FIND','M1-IMAGE-CACHE'])
        pool = Flow(self.db, field, self.rev, frontier.BASE, {'measure':Action(lambda _:Result({}))},
                    window=ProviderWindow(self.db.parent))
        pool.add([Spec('one','measure'),Spec('two','measure')])
        pool.finish(pool.claim(), Result({}))
        self.assertEqual(self.registry.blocked()[check],{field:'pending'})
        self.assertEqual(self.pipeline.remaining,1)
        return old, field

    def tick_refill(self):
        added, errors = self.pipeline.run(self.registry, self.attached, self.registry.blocked(),
                                          discover=False, local_only=False)
        self.assertFalse(errors)
        return added

    def test_paired_refill_uses_a_settled_tree_only_for_the_new_proposal(self):
        old, field = self.proposal_refill()
        frontier.workspace_space.return_value = 1
        proposal, = self.tick_refill()
        plan = self.registry.load(proposal)
        self.assertEqual(plan.observation,old)
        self.assertEqual(plan.topics,['M1-FIND','M1-IMAGE-CACHE'])
        self.assertEqual(self.pipeline.remaining,0)
        self.assertEqual(self.pipeline.reports[-1]['added'],[proposal])
        self.assertTrue(self.pipeline.reports[-1]['proposal_alternate_source'])
        self.assertFalse(self.tick_refill())
        self.warm.clear()
        again = self.auto(1,propose=True,attached=self.attached)
        self.assertIn('proposals_deferred',again)
        self.assertFalse(again['names'])
        self.warm.add(field)
        only_current = self.auto(1,propose=True,attached=self.attached,apply=True)
        self.assertEqual(only_current['proposed'],{proposal:plan.topics})
        self.assertFalse(only_current['added'] or only_current['names'])
        self.warm.add(old)
        self.assertEqual(self.auto(1,propose=True,attached=self.attached)['names'],[proposal])
        self.assertNotEqual(self.registry.load(proposal).observation,field)

    def test_unpaired_refill_preserves_the_existing_source_choice(self):
        _, field = self.proposal_refill(paired=False)
        proposal, = self.tick_refill()
        self.assertNotIn('proposal_alternate_source',self.pipeline.reports[-1])
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.tree.assert_not_called()

    def test_paired_refill_skips_a_retired_source(self):
        old, field = self.proposal_refill()
        self.warm.remove(old)
        proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.tree.assert_not_called()

    def test_paired_refill_skips_a_changed_checkout(self):
        old, field = self.proposal_refill()
        self.tree.side_effect = Halt('changed detached tree')
        proposal, = self.tick_refill()
        self.tree.assert_called_once_with(frontier.checkout_root(frontier.I)/old,self.rev)
        self.assertEqual(self.registry.load(proposal).observation,field)

    def test_paired_refill_preserves_observer_load_priority(self):
        old, field = self.proposal_refill()
        self.registry.put(Plan('busy',self.rev,'routes',topics=['M0-ONE'],observation=old,contract='f'*64))
        self.attached.append('busy')
        proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.tree.assert_not_called()

    def test_paired_refill_avoids_an_outstanding_assessment(self):
        old, field = self.proposal_refill(completed=False)
        proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.tree.assert_not_called()

    def test_paired_refill_never_rebinds_an_existing_proposal(self):
        old, field = self.proposal_refill()
        pinned = self.auto(1,propose=True,attached=self.attached,apply=True)['proposals']
        self.assertEqual(pinned['field'],field)
        self.assertEqual(self.tick_refill(),(pinned['name'],))
        self.assertEqual(self.registry.load(pinned['name']).observation,field)
        self.assertFalse(self.pipeline.reports[-1]['added'])
        self.tree.assert_not_called()

    def test_paired_refill_skips_a_source_with_a_pending_external_observer(self):
        old, field = self.proposal_refill()
        self.registry.put(Plan('outside',self.rev,'routes',topics=['M0-ONE'],observation=old,contract='f'*64))
        proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.tree.assert_not_called()

    def test_paired_refill_does_not_prefer_a_paused_field(self):
        from ledger import transition
        old, field = self.proposal_refill()
        transition(self.db,old,'pause')
        proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.tree.assert_not_called()

    def test_paired_refill_does_not_reuse_a_warming_hint_after_reconnect(self):
        old, field = self.proposal_refill()
        replay = self.auto(1,attached=self.attached[:2],apply=True)
        self.assertEqual(replay['resuming'],[field])
        self.assertFalse(replay['added'])
        self.pipeline.seed(replay)
        proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.tree.assert_not_called()

    def test_stale_idle_source_does_not_hide_a_valid_peer(self):
        from shutil import copytree
        old, _ = self.proposal_refill()
        earlier = 'field-000'
        self.assertLess(earlier, old)
        self.warm.add(earlier)
        tree = self.old_tree.parent / earlier
        copytree(self.old_tree, tree)
        marker = self.marker.parent.parent / earlier / 'npm-deps'
        marker.parent.mkdir(parents=True)
        marker.write_text('stale')
        candidates = {old, earlier}
        self.assertEqual(frontier.idle_source(self.registry, (), candidates, self.rev), old)
        self.assertEqual(marker.read_text(), 'stale')
        marker.write_text(self.marker.read_text())
        self.assertEqual(frontier.idle_source(self.registry, (), candidates, self.rev), earlier)
        def checked(path, revision):
            if path == tree:
                raise Halt('changed')
        self.tree.side_effect = checked
        self.assertEqual(frontier.idle_source(self.registry, (), candidates, self.rev), old)
        self.tree.side_effect = Halt('changed')
        self.assertIsNone(frontier.idle_source(self.registry, (), candidates, self.rev))

    def test_paired_refill_rejects_a_stale_install_marker(self):
        _, field = self.proposal_refill()
        self.marker.write_text('stale')
        proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.assertEqual(self.marker.read_text(),'stale')

    def test_paired_refill_does_not_reinstall_a_missing_lockfile(self):
        _, field = self.proposal_refill()
        lock = self.old_tree/'tools/node-compat/package-lock.json'
        lock.unlink()
        proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)
        self.assertFalse(lock.exists())

    def test_paired_refill_uses_original_source_on_marker_read_failure(self):
        _, field = self.proposal_refill()
        read = Path.read_text
        def checked(path, *args, **kwargs):
            if path==self.marker:raise PermissionError('fixture')
            return read(path,*args,**kwargs)
        with patch.object(Path,'read_text',checked):
            proposal, = self.tick_refill()
        self.assertEqual(self.registry.load(proposal).observation,field)

    def test_refill_avoids_the_attached_proposal_source_if_another_is_installed(self):
        from capacity import ProviderWindow
        from refill import Pipeline
        from routing import Routing
        other, = self.auto(1, topics=['M1-CI'], apply=True)['fields']
        self.finish_field(other)
        field, = self.auto(1, topics=['M1-SAVE'], apply=True)['fields']
        self.add_unregistered()
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        self.enterContext(patch.object(frontier, 'installed', return_value=True))
        topics = ['M1-SAVE', 'M0-ONE']
        initial = self.auto(2, topics=topics, apply=True, propose=True, triage=True)
        self.assertEqual(initial['proposals']['field'], field)
        pool = Flow(self.db, field, self.rev, frontier.BASE,
                    {'measure': Action(lambda _: Result({}))}, window=ProviderWindow(self.db.parent))
        pool.add([Spec('one', 'measure'), Spec('two', 'measure')])
        pool.finish(pool.claim(), Result({}))
        router = Pipeline(Routing(), 1, 1, topics, initial, workers=LIMIT, automatic=True,
                          propose=True, triage=True)
        with patch('refill.git', side_effect=self.git):
            children, errors = router.run(self.registry, initial['names'], self.registry.blocked(),
                                          discover=False, local_only=False)
        self.assertFalse(errors)
        self.assertEqual((router.status, router.remaining), ('limit', 0))
        child, = children
        route = self.registry.load(child)
        self.assertEqual((route.mode, route.observation, route.topics), ('routes', other, ['M0-ONE']))
        self.assertEqual(router.reports[-1]['added'], [child])

    def test_proposals_are_opt_in_and_reuse_the_verified_origin_without_duplicate_drafts(self):
        self.add_unregistered()
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        self.assertNotIn('proposals', self.auto(3))
        self.assertNotIn('proposals', self.auto(1, propose=True))
        options = dict(propose=True, triage=True)
        preview = self.auto(2, **options)
        self.assertNotIn('triage', preview)
        self.assertEqual(self.registry.pending(), [])
        self.assertEqual(preview['proposals']['topics'], ['M1-SAVE'])
        run = self.auto(3, apply=True, **options)
        self.assertEqual(len(run['names']), 4)
        name = run['proposals']['name']
        self.assertEqual(name, preview['proposals']['name'])
        self.assertEqual(self.registry.load(name).observation, run['fields'][0])
        self.assertEqual(run['triage']['field'], run['proposals']['field'])
        self.assertEqual(self.registry.load(name).mode, 'proposals')
        self.assertNotEqual(name, run['triage']['name'])
        self.assertFalse(self.auto(3, **options, apply=True)['added'])
        self.assertTrue(self.auto(3, **options)['proposals']['resuming'])
        self.assertNotIn('proposals', self.auto(3, propose=True, topics=['M0-ONE']))
        with patch('proposals.architecture_base', return_value='c'*40):
            with self.assertRaisesRegex(Halt, 'proposals inputs changed'):
                self.auto(3, propose=True)
        from ledger import transition
        pool = Flow(self.db, name, self.rev, frontier.BASE, {'develop': Action(lambda _: Result({}))})
        pool.add([Spec('edit','develop')])
        transition(self.db, name, 'pause')
        settled = self.auto(3, apply=True, **options)
        self.assertNotIn(name, settled['names'])
        self.assertEqual(settled['proposed'], {name: ['M1-SAVE']})

    def test_triage_uses_one_spare_group_and_no_acceptance_edge(self):
        self.add_unregistered()
        self.assertNotIn('triage', self.auto())
        self.assertNotIn('triage', self.auto(1, triage=True))
        preview = self.auto(2, triage=True)
        self.assertEqual(self.registry.pending(), [])
        name = preview['triage']['name']
        self.assertEqual(preview['names'], preview['fields'] + preview['reviews'] + [name])
        self.assertEqual(preview['added'], [])
        run = self.auto(2, triage=True, apply=True)
        self.assertEqual(run['names'], preview['names'])
        self.assertEqual(run['added'], preview['names'])
        proposal = self.registry.load(name)
        self.assertEqual(proposal.mode, 'routes')
        self.assertEqual(proposal.observation, run['fields'][0])
        self.assertEqual(proposal.topics, ['M0-ONE', 'M0-TWO'])
        self.assertEqual(proposal.topics, run['unregistered'])
        with self.assertRaises(Halt):
            self.registry.put(Plan('consumer', self.rev, after=[name]))
        again = self.auto(2, triage=True, apply=True)
        self.assertEqual(again['names'], preview['names'])
        self.assertFalse(again['added'])

    def test_refill_preserves_a_pending_proposal_while_its_original_field_installs(self):
        import catalog_routes
        from refill import Pipeline
        from routing import Routing
        self.add_unregistered()
        self.rows.append(dict(self.rows[0], id='M1-CI'))
        self.enterContext(patch('proposals.catalog', return_value=self.rows))
        self.enterContext(patch('proposals.architecture_base', return_value='a'*40))
        old = self.auto(3, apply=True, propose=True)
        cold, other = old['fields']
        self.assertEqual(old['proposals']['field'], cold)
        proposal = old['proposals']['name']
        self.registry.put(catalog_routes.plan('manual', self.registry.load(cold), ['M0-ONE']))
        self.finish_field(other)
        ready = {other}
        self.enterContext(patch.object(frontier, 'installed', side_effect=lambda _, name: name in ready))
        resumed = self.auto(2, apply=True, propose=True)
        self.assertEqual(resumed['resuming'], [cold])
        names = resumed['names']
        manual = self.auto(1, triage=True, topics=['M0-ONE'], attached=names)
        self.assertFalse(manual['names'])
        self.assertNotIn('triage_deferred', manual)
        review, = resumed['pending_reviews']
        pool = Flow(self.db, review, self.rev, frontier.BASE, {'assess': Action(lambda _: Result({}))})
        pool.add([Spec('read', 'assess')])
        pool.run()
        router = Pipeline(Routing(), 1, 1, [], resumed, workers=LIMIT, automatic=True, propose=True)
        def tick():
            return router.run(self.registry, names, self.registry.blocked(), discover=False, local_only=False)
        with patch('refill.git', side_effect=self.git):
            self.assertEqual(tick(), ((), {}))
            self.assertEqual((router.status, router.remaining), ('awaiting', 1))
            before = router.stamp(self.registry, names, self.registry.blocked())
            ready.add(cold)
            self.assertNotEqual(router.stamp(self.registry, names, self.registry.blocked()), before)
            self.assertEqual(tick(), ((proposal,), {}))
            self.assertEqual(router.reports[-1]['added'], [])
            self.assertEqual((router.status, router.remaining), ('limit', 0))
            self.assertEqual(tick(), ((), {}))

    def test_no_triage_on_a_paused_completed_or_partially_requested_route(self):
        self.add_unregistered()
        run = self.auto(2, triage=True, apply=True)
        name = run['triage']['name']
        pool = Flow(self.db, name, self.rev, frontier.BASE, {'assign': Action(lambda _: Result({}))})
        pool.add([Spec('read', 'assign')])
        self.assertNotIn('triage', self.auto(2, triage=True, topics=['M1-SAVE', 'M0-ONE']))
        pool.pause()
        self.assertNotIn('triage', self.auto(2, triage=True, apply=True))
        pool.resume()
        self.assertEqual(self.auto(2, triage=True)['triage']['name'], name)
        pool.run()
        end = self.auto(2, triage=True, apply=True)
        self.assertNotIn('triage', end)
        self.assertFalse(end['added'])
        self.assertEqual(end['unregistered'], ['M0-ONE', 'M0-TWO'])

    def test_refill_never_spends_another_group_on_the_attached_route(self):
        self.add_unregistered()
        known = self.auto(2, triage=True, apply=True)
        field = known['fields'][0]
        self.finish_field(field)
        with patch.object(frontier, 'installed', return_value=True):
            other = self.auto(1, triage=True, apply=True, attached=known['names'])
        self.assertFalse(other['names'])
        self.assertIn(known['triage']['name'], other['routed'])

    def test_refill_can_observe_an_attached_field_before_its_review_finishes(self):
        self.add_unregistered()
        known = self.auto(1, triage=True, apply=True)
        field = known['fields'][0]
        self.assertNotIn('triage', known)
        with patch.object(frontier, 'installed', return_value=False):
            cold = self.auto(1, triage=True, attached=known['names'])
            self.assertFalse(cold['names'])
            self.assertIn('triage_deferred', cold)
        with patch.object(frontier, 'installed', return_value=True):
            preview = self.auto(1, triage=True, attached=known['names'])
            self.assertEqual(preview['triage']['field'], field)
            self.assertEqual(preview['names'], [preview['triage']['name']])
            run = self.auto(1, triage=True, attached=known['names'], apply=True)
            self.assertEqual(run['added'], preview['names'])
            self.assertFalse(self.auto(1, triage=True, attached=known['names']+run['names'])['names'])
        self.assertEqual(self.registry.blocked()[known['reviews'][0]], {field:'pending'})

    def test_triage_never_invents_a_checkout_or_recovers_manual_work(self):
        import catalog_routes
        self.add_unregistered()
        only = self.auto(2, triage=True, apply=True, topics=['M0-ONE'])
        self.assertEqual(only['names'], [])
        self.assertEqual(only['unregistered'], ['M0-ONE'])
        self.assertEqual(self.registry.pending(), [])
        first = self.pick()
        field = self.registry.load(first['fields'][0])
        self.registry.put(catalog_routes.plan('manual', field, ['M0-ONE']))
        run = self.auto(2, triage=True, apply=True)
        self.assertNotIn('manual', run['names'])
        self.assertEqual(run['triage']['topics'], ['M0-TWO'])
        self.assertEqual(self.registry.load(run['triage']['name']).topics, ['M0-TWO'])
        with patch.object(frontier, 'workspace_space', return_value=0):
            self.assertEqual(self.auto(2, triage=True, apply=True)['names'], [])

    def test_pause_during_scope_check_holds_new_observer_until_next_selection(self):
        import time
        self.add_unregistered()
        self.pick()
        def pause(_):
            with self.registry.pool.transaction() as c:
                c.execute("CREATE TABLE IF NOT EXISTS flow_capacity(owner TEXT PRIMARY KEY,target,expires)")
                c.execute("INSERT OR REPLACE INTO flow_capacity VALUES(?,?,?)",('peer',0,time.time()+10))
        with patch.object(frontier,'scoped',side_effect=pause):
            result=self.auto(2,triage=True,apply=True)
        self.assertTrue(result['capacity']['paused'])
        self.assertNotIn('triage',result)
        with self.registry.pool.transaction() as c:
            self.assertFalse(list(frontier.declarations(c,self.rev,frontier.BASE,'routes')))
            c.execute("DELETE FROM flow_capacity WHERE owner='peer'")
        self.assertIn('triage',self.auto(2,triage=True,apply=True))

    def test_simultaneous_manual_registration_cannot_create_overlapping_triage(self):
        import catalog_routes
        self.add_unregistered()
        field = self.registry.load(self.pick()['fields'][0])
        other = catalog_routes.plan('other', field, ['M0-ONE'])
        with patch.object(frontier, 'scoped', side_effect=lambda _: self.registry.put(other)):
            with self.assertRaisesRegex(Halt, 'already reserved'):
                self.auto(2, triage=True, apply=True)
        with self.registry.pool.transaction() as db:
            self.assertEqual(list(frontier.declarations(db, self.rev, frontier.BASE, 'routes')), [other])
        next_run = self.auto(2, triage=True, apply=True)
        self.assertEqual(next_run['triage']['topics'], ['M0-TWO'])

    def test_triage_rejects_a_changed_architecture_target_without_rekeying_queue(self):
        self.add_unregistered()
        run = self.auto(2, triage=True, apply=True)
        item = self.registry.load(run['triage']['name'])
        self.assertEqual(item.base, frontier.BASE)
        with patch('catalog_routes.architecture_base', return_value='c'*40):
            with self.assertRaisesRegex(Halt, 'triage inputs changed'):
                self.auto(2, triage=True, apply=True)
        self.assertEqual(self.registry.load(item.name).record(), item.record())

    def test_a_full_budget_of_due_assessments_leaves_no_room_for_an_observer(self):
        self.add_unregistered()
        first = self.pick()
        self.finish_field(first['fields'][0])
        with patch.object(frontier, 'installed', return_value=True):
            selected = self.auto(1, triage=True, apply=True)
        self.assertEqual(selected['names'], first['reviews'])
        self.assertNotIn('triage', selected)
        self.assertFalse(selected['added'])

    def test_triage_can_reuse_an_installed_verified_checkout_without_reopening_it(self):
        self.add_unregistered()
        first = self.pick()
        self.finish_field(first['fields'][0])
        with patch.object(frontier, 'installed', return_value=True):
            run = self.auto(1, triage=True, topics=['M0-ONE'], apply=True)
            self.assertFalse(run['fields'] or run['reviews'])
            self.assertEqual(run['names'], [run['triage']['name']])
            self.assertEqual(self.registry.load(run['names'][0]).observation, first['fields'][0])
            self.assertEqual(self.auto(1, triage=True, topics=['M0-ONE'])['names'], run['names'])
        with patch.object(frontier, 'installed', return_value=False):
            self.assertFalse(self.auto(1, triage=True, topics=['M0-ONE'])['names'])

    def test_triage_cli_requires_explicit_auto_and_preview_is_read_only(self):
        self.add_unregistered()
        with self.assertRaises(Halt):
            cli.main(['frontier', '--triage'])
        with patch('cli.display') as output:
            self.assertEqual(cli.main(['frontier', '--auto', '--triage', '--groups', '2']), 0)
            self.assertEqual(output.call_args.args[0]['triage']['topics'], ['M0-ONE', 'M0-TWO'])
        self.assertFalse(self.registry.pending())

    def test_review_selector_only_attaches_completed_current_pairs_and_never_creates(self):
        first=self.pick()
        field=first['fields'][0]
        self.assertFalse(frontier.pending_reviews(groups=1)['reviews'])
        self.finish_field(field)
        before=self.registry.pending()
        scope=self.registry.load(field).topics
        self.assertEqual(frontier.pending_reviews(groups=1,topics=scope)['reviews'],first['reviews'])
        outside=set(r['id'] for r in self.rows)-set(scope)
        self.assertFalse(frontier.pending_reviews(groups=1,topics=outside)['reviews'])
        self.assertEqual(before,self.registry.pending())
        with patch.object(frontier,'workspace_space',return_value=100):
            self.assertEqual(frontier.pending_reviews(groups=1)['deferred_space'],first['reviews'])
        self.rev='c'*40
        self.assertEqual(frontier.pending_reviews(groups=1)['reviews'],[])

    def test_no_review_after_pause_failed_gate_or_manual_definition(self):
        first=frontier.local_batches(width=1,groups=2,workers=LIMIT,topics=(),linux=True)
        a,b=first['fields']
        self.finish_field(a,True)
        self.finish_field(b)
        self.assertEqual(frontier.pending_reviews(groups=2)['reviews'],first['reviews'][1:])
        review=first['reviews'][1]
        flow=Flow(self.db,review,self.rev,frontier.BASE,{'assess':Action(lambda _:Result({}))})
        flow.add([Spec('read','assess')])
        flow.pause()
        self.registry.put(frontier.make('manual-review',self.registry.load(b)))
        self.assertEqual(frontier.pending_reviews(groups=2)['reviews'],[])
        with flow.transaction() as c:self.assertEqual(flow._run(c)['state'],'paused')

    def test_no_work_does_not_prompt_or_run_unrelated_deliveries(self):
        from live import main
        with patch('live.session.unlock') as unlock,patch('live.Station') as station,patch('builtins.print'):
            self.assertEqual(main(['--pending-reviews','1']),2)
            unlock.assert_not_called()
            station.assert_not_called()
