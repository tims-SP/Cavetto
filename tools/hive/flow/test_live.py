import json
import unittest
from io import StringIO
from unittest.mock import Mock, patch
from types import SimpleNamespace
from live import admission,main
from graph import LIMIT
from refill import Pipeline

class StartupTimingTests(unittest.TestCase):
    def test_only_relative_startup_times_reach_stderr_before_dispatch(self):
        plan = dict(names=['private-batch'], revision='a' * 40)
        for provider, seconds in (('codex', 4), ('other', None)):
            now = 123456.
            def spend(delay, value=None):
                nonlocal now
                now += delay
                return value
            def select(**options):
                return spend(8 if options.get('apply') else 1, plan)
            with patch('live.monotonic', side_effect=lambda: now), patch('model_session.name', provider), \
                    patch('live.session') as session, patch('engine.probe_provider', side_effect=lambda: spend(4)), \
                    patch('frontier.autonomous', side_effect=select), patch('live.Station') as station, \
                    patch('sys.stderr', StringIO()) as log, patch('sys.stdout', StringIO()) as output:
                session.PROVIDER, session.MODEL = 'private-provider', 'private-model'
                session.unlock.side_effect = lambda: spend(2)
                station.side_effect = lambda: spend(16, station.return_value)
                station.return_value.cache = None
                def run(*args, **kwargs):
                    self.assertTrue(log.getvalue().startswith('live startup '))
                    return spend(32, dict(batches={}, errors={}, waiting={}, finished=True, timed_out=False))
                station.return_value.run.side_effect = run
                self.assertEqual(main(['--auto', '1', '--no-auto-capacity']), 0)
            self.assertEqual(json.loads(log.getvalue().removeprefix('live startup ')), dict(
                seconds=27 + (seconds or 0), setup_seconds=1, unlock_seconds=2, probe_seconds=seconds,
                admission_seconds=8, station_seconds=16))
            self.assertEqual(output.getvalue(), 'auto ' + json.dumps(plan) + '\nprivate-provider private-model attached\n{}\n')
            session.close.assert_called_once()

    def test_startup_diagnostics_cannot_hide_dispatch_failure(self):
        with patch('live.session') as session, patch('engine.probe_provider'), patch('builtins.print'), \
                patch('live.Station') as station:
            station.return_value.run.side_effect = RuntimeError('dispatch failed')
            for stream in (None, Mock(write=Mock(side_effect=BrokenPipeError)), Mock(flush=Mock(side_effect=ValueError))):
                with patch('sys.stderr', stream), self.assertRaisesRegex(RuntimeError, 'dispatch failed'):
                    main(['example', '--no-auto-capacity'])
            self.assertEqual(session.close.call_count, 3)

class AdmissionTests(unittest.TestCase):
    def test_codex_preflight_failure_does_not_reserve_or_dispatch(self):
        from capacity import ProviderPaused
        with patch('model_session.name', 'codex'), patch('live.session.unlock'), \
                patch('engine.probe_provider', side_effect=ProviderPaused(1, "authentication")), \
                patch('live.session.close') as close, patch('live.admission') as admit, \
                patch('live.Station') as station:
            with self.assertRaises(ProviderPaused):
                main(['--frontier', '1'])
            admit.assert_not_called()
            station.assert_not_called()
            close.assert_called_once()


    def args(self,**changes):
        a=dict(names=['old','old'],frontier=None,width=None,topic=[])
        a.update(changes)
        return SimpleNamespace(**a)
    def test_never_widen_an_explicit_request(self):
        with patch('frontier.frontier') as plan:
            self.assertEqual(admission(self.args()),(['old'],None))
            with self.assertRaises(ValueError):admission(self.args(topic=['M1-SAVE']))
            plan.assert_not_called()
    def test_finite_and_pinned(self):
        answer=dict(revision='a'*40,added=['field-a','assess-a'],batches=[{'cases':30}],
                    held={'blocked':'dependencies'},remaining=['next'],unregistered=[],reserved={'suite':['old']})
        with patch('frontier.frontier',return_value=answer) as plan:
            names,brief=admission(self.args(frontier=1,topic=['M1-SAVE']))
            plan.assert_called_once_with(apply=True,topics=('M1-SAVE',),width=25,groups=1,workers=None)
            self.assertEqual(names,['old','field-a','assess-a'])
            self.assertEqual([brief[k] for k in ['cases','remaining','reserved','held']],[30,1,1,1])
    def test_empty_frontier_no_discovery(self):
        with patch('engine.probe_provider'), patch('live.session.unlock'),patch('live.session.close') as close,patch('live.Station') as station, \
                patch('live.admission',return_value=([],{'added':[]})),patch('builtins.print'):
            self.assertEqual(main(['--frontier','2']),0)
            station.assert_not_called()
            close.assert_called_once()
    def test_invalid_arguments_never_reserve(self):
        with patch('live.session.unlock') as session,patch('sys.stderr'):
            for argv in [['--topic','M1-CI'],['--frontier','5'],['--frontier','1','--seconds','0'],
                         ['--frontier','1','--width','0']]:
                with self.assertRaises(SystemExit):main(argv)
            session.assert_not_called()

class LiveWorkersTests(unittest.TestCase):
    def test_no_workers_for_unrelated_work_or_outside_the_global_limit(self):
        from graph import LIMIT
        with patch('live.session.unlock') as session,patch('sys.stderr'):
            for args in [['--workers','1'],['--workers','0','--frontier','1'],
                         ['--workers',str(LIMIT+1),'--frontier','1']]:
                with self.assertRaises(SystemExit):main(args)
        session.assert_not_called()

    def test_no_space_is_not_success_and_the_session_is_closed(self):
        from graph import LIMIT
        answer=dict(revision='a'*40,added=[],batches=[],capacity={'admitted':0},
                    held={},remaining=['M1-CI'],unregistered=[],reserved={})
        with patch('engine.probe_provider'), patch('live.session.unlock'),patch('live.session.close') as close,patch('live.Station') as station, \
                patch('frontier.frontier',return_value=answer) as plan,patch('builtins.print'):
            self.assertNotEqual(main(['--frontier','1','--workers',str(LIMIT)]),0)
            self.assertEqual(plan.call_args.kwargs['workers'],LIMIT)
            station.assert_not_called()
            close.assert_called_once()

class AutonomousTests(unittest.TestCase):
    def test_adaptive_slots_require_auto_before_provider_or_queue_access(self):
        with patch('live.session.unlock') as unlock, patch('sys.stderr'), patch('live.Station') as station:
            for args in ([], ['--discover'], ['--frontier','1'], ['--pending-reviews','1']):
                with self.assertRaises(SystemExit):
                    main([*args,'--auto-capacity'])
            unlock.assert_not_called()
            station.assert_not_called()

    def test_automatic_capacity_can_be_disabled_independently_of_local_workers(self):
        plan=dict(names=['field-a','assess-a'],fields=['field-a'],added=[],pending_reviews=[],
                  revision='e'*40,remaining=[])
        with patch('live.session.unlock'), patch('live.session.close'), patch('engine.probe_provider'), \
                patch('live.Station') as station, patch('frontier.autonomous',return_value=plan), \
                patch('adaptive.Admission') as init, patch('builtins.print') as output:
            station.return_value.cache=None
            station.return_value.run.return_value=dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            init.return_value.summary.return_value={'target': LIMIT}
            self.assertEqual(main(['--auto','2','--auto-workers','--no-auto-capacity']),0)
            init.assert_not_called()
            self.assertEqual(main(['--auto','2','--auto-workers']),0)
            init.assert_called_once_with()
            init.reset_mock()
            with patch('live.ADAPTIVE_MAX',45):
                self.assertEqual(main(['--auto','2','--auto-workers']),0)
                init.assert_not_called()
                self.assertEqual(main(['--auto','2','--auto-capacity']),0)
                init.assert_called_once_with()
            self.assertIs(station.return_value.fleet.admission,init.return_value)
            output.assert_any_call('adaptive capacity','{"target": '+str(LIMIT)+'}')

    def test_auto_workers_is_exclusive_and_requires_auto_before_unlock(self):
        import cli
        from graph import Halt
        with patch('live.session.unlock') as unlock,patch('sys.stderr'),patch('frontier.autonomous') as choose:
            for flags in ([],['--frontier','1'],['--pending-reviews','1'],['--auto','1','--workers','5']):
                with self.assertRaises(SystemExit):main([*flags,'--auto-workers'])
            for flags in ([],['--run-local'],['--apply']):
                with self.assertRaises(Halt):cli.main(['frontier',*flags,'--auto-workers'])
            with self.assertRaises(SystemExit):cli.main(['frontier','--auto','--auto-workers','--workers','5'])
            unlock.assert_not_called()
            choose.assert_not_called()

    def test_auto_workers_does_not_request_explicit_full_width_preheating(self):
        plan=dict(names=['field-a','assess-a'],fields=['field-a'],added=[],pending_reviews=[],
                  revision='e'*40,remaining=[])
        with patch('live.session.unlock'),patch('live.session.close'),patch('builtins.print'),\
                patch('engine.probe_provider'),patch('live.Station') as station,\
                patch('frontier.effective_workers',return_value=LIMIT) as detect,\
                patch('frontier.autonomous',return_value=plan) as pick:
            station.return_value.cache=None
            station.return_value.run.return_value=dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            for flags,value in (([],None),(['--workers','2'],2),(['--auto-workers'],LIMIT)):
                pick.reset_mock()
                self.assertEqual(main(['--auto','2','--refill','1',*flags]),0)
                self.assertEqual([c.kwargs['workers'] for c in pick.call_args_list],[value,value])
                args=station.return_value.run.call_args.kwargs
                self.assertNotIn('initial',args)
                self.assertIsInstance(args['router'],Pipeline)
                self.assertEqual(args['router'].workers,value)
            detect.assert_called_once_with()

    def test_throughput_requires_auto_before_unlock_or_registration(self):
        with patch('live.session.unlock') as unlock, patch('sys.stderr'):
            for flags in ([], ['--frontier', '1'], ['--pending-reviews', '1'], ['manual']):
                with self.assertRaises(SystemExit):
                    main([*flags, '--throughput'])
        unlock.assert_not_called()

    def test_local_ready_and_cargo_first_require_auto_and_propagate_to_both_selections_and_refill(self):
        import cli
        from graph import Halt
        with patch('live.session.unlock') as unlock,patch('sys.stderr'):
            for option in ('--local-ready','--cargo-first'):
                for action in (['--frontier','1'],['--pending-reviews','1'],['manual']):
                    with self.assertRaises(SystemExit):main([*action,option])
                for action in ([],['--run-local'],['--apply']):
                    with self.assertRaises(Halt):cli.main(['frontier',*action,option])
            unlock.assert_not_called()
        plan=dict(names=['field-a','assess-a'],fields=['field-a'],added=[],pending_reviews=[],
                  revision='e'*40,remaining=[])
        with patch('live.session.unlock'),patch('live.session.close'),patch('builtins.print'),\
                patch('engine.probe_provider'),patch('live.Station') as station,\
                patch('frontier.autonomous',return_value=plan) as pick:
            station.return_value.cache=None
            station.return_value.run.return_value=dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(main(['--auto','2','--auto-width','--local-ready','--cargo-first','--refill','1']),0)
            for key in ('local_ready','cargo_first'):
                self.assertEqual([c.kwargs[key] for c in pick.call_args_list],[True,True])
                self.assertTrue(getattr(station.return_value.run.call_args.kwargs['router'],key))

    def test_group_proposals_is_explicit_at_preview_and_initial_registration(self):
        import cli
        from graph import Halt
        flag='--group-proposals'
        with patch('live.session.unlock') as unlock,patch('sys.stderr'):
            for flags in ([],['--auto-width'],['--propose'],['--propose','--width','25']):
                with self.assertRaises(SystemExit):main(['--auto','2',flag,*flags])
                with self.assertRaises(Halt):cli.main(['frontier','--auto',flag,*flags])
            with self.assertRaises(Halt):cli.main(['frontier',flag])
            with self.assertRaises(SystemExit):main(['manual',flag])
            unlock.assert_not_called()
        plan=dict(names=['field-a','assess-a'],fields=['field-a'],added=[],pending_reviews=[],
                  revision='e'*40,remaining=[])
        flags=[flag,'--auto-width','--propose']
        with patch('live.session.unlock'),patch('live.session.close'),patch('builtins.print'),\
                patch('engine.probe_provider'),patch('live.Station') as station,\
                patch('frontier.autonomous',return_value=plan) as pick:
            station.return_value.cache=None
            station.return_value.run.return_value=dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(cli.main(['frontier','--auto','--groups','2',*flags]),0)
            self.assertEqual(main(['--auto','2',*flags]),0)
            self.assertEqual([c.kwargs['group_proposals'] for c in pick.call_args_list],[True]*3)

    def test_auto_width_is_opt_in_and_exclusive_even_with_explicit_default(self):
        import cli
        from graph import Halt
        with patch('live.session.unlock') as unlock,patch('sys.stderr'):
            for flags in (['--frontier','1'],['--auto','1','--width','25'],['--pending-reviews','1']):
                with self.assertRaises(SystemExit):main([*flags,'--auto-width'])
            with self.assertRaises(Halt):cli.main(['frontier','--apply','--auto-width'])
            with self.assertRaises(SystemExit):cli.main(['frontier','--auto','--auto-width','--width','25'])
        unlock.assert_not_called()

    def test_auto_width_is_reselected_for_live_and_passed_to_refill(self):
        plan=dict(names=['field-a','assess-a'],fields=['field-a'],added=[],pending_reviews=[],
                  revision='e'*40,remaining=['later'],auto_width=dict(target=54,groups=1))
        with patch('live.session.unlock'),patch('live.session.close'),patch('builtins.print'),\
                patch('engine.probe_provider'),patch('live.Station') as station,\
                patch('frontier.autonomous',return_value=plan) as pick:
            station.return_value.cache=None
            station.return_value.run.return_value=dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            for args,width in (([],25),(['--width','100'],100),(['--auto-width'],'auto')):
                pick.reset_mock()
                self.assertEqual(main(['--auto','2','--refill','1',*args]),0)
                self.assertEqual([call.kwargs['width'] for call in pick.call_args_list],[width,width])
                self.assertEqual(station.return_value.run.call_args.kwargs['router'].width,width)

    def test_does_not_mix_explicit_work_or_unbounded_selection(self):
        with patch('live.session.unlock') as unlock, patch('sys.stderr'):
            for flags in [['--resume'],['--discover'],['manual'],['--frontier','1'],['--pending-reviews','1'],
                          ['--after-delivery','1'],['--refill','4'],['--refill','0'],['--feed'],['--settings'],['--workers',str(LIMIT+1)]]:
                with self.subTest(flags=flags), self.assertRaises(SystemExit):
                    main(['--auto','1',*flags])
        unlock.assert_not_called()

    def test_no_provider_or_reservation_when_nothing_can_run(self):
        with patch('live.session.unlock') as unlock, patch('live.Station') as station, \
                patch('frontier.autonomous', return_value={'names':[]}) as pick, patch('builtins.print'):
            self.assertEqual(main(['--auto','4','--workers',str(LIMIT)]), 2)
            self.assertEqual(pick.call_count, 1)
            self.assertFalse(pick.call_args.kwargs.get('apply'))
        unlock.assert_not_called()
        station.assert_not_called()

    def test_bounded_refill_carries_the_final_auto_selection_and_limits(self):
        plan = dict(names=['field-a','assess-a'], fields=['field-a'], added=[], pending_reviews=[],
                    revision='e'*40, remaining=['later'])
        with patch('live.session.unlock'), patch('live.session.close'), patch('builtins.print'), \
                patch('engine.probe_provider'), patch('live.Station') as station, \
                patch('frontier.autonomous', side_effect=[dict(plan,names=['prior']), plan]):
            station.return_value.cache = None
            station.return_value.run.return_value = dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(main(['--auto','2','--refill','3','--triage','--width','19',
                                   '--workers','4','--topic','M1-RUNE']), 0)
            call = station.return_value.run.call_args
            self.assertEqual(call.args[0], plan['names'])
            self.assertNotIn('initial', call.kwargs)
            pipeline = call.kwargs['router']
            self.assertEqual((pipeline.remaining, pipeline.width, pipeline.workers), (3,19,4))
            self.assertEqual((pipeline.topics, pipeline.triage), (('M1-RUNE',), True))
            self.assertEqual((pipeline.targets, pipeline.revision), (('field-a',), plan['revision']))
            self.assertFalse(call.kwargs['discover'] or call.kwargs['resume'])

    def test_triage_only_with_auto_and_both_selection_passes_are_explicit(self):
        with patch('live.session.unlock') as unlocked, patch('sys.stderr'), self.assertRaises(SystemExit):
            main(['--frontier', '1', '--propose'])
        unlocked.assert_not_called()
        with patch('live.session.unlock') as unlock, patch('sys.stderr'), self.assertRaises(SystemExit):
            main(['--frontier', '1', '--triage'])
        unlock.assert_not_called()
        preview = {'names': ['triage-example'], 'revision': 'a' * 40}
        with patch('live.session.unlock'), patch('live.session.close'), patch('builtins.print'), \
                patch('model_session.name', 'codex'), patch('engine.probe_provider'), \
                patch('live.Station') as station, patch('frontier.autonomous', return_value=preview) as select:
            station.return_value.cache = None
            station.return_value.run.return_value = dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(main(['--auto', '2', '--triage', '--propose']), 0)
            self.assertEqual([call.kwargs['propose'] for call in select.call_args_list], [True, True])
            self.assertEqual([call.kwargs['triage'] for call in select.call_args_list], [True, True])
            self.assertEqual(select.call_args.kwargs['revision'], preview['revision'])
            self.assertEqual(station.return_value.run.call_args.args[0], preview['names'])
            self.assertNotIn('initial', station.return_value.run.call_args.kwargs)

    def test_probe_precedes_reservation_and_reselection_stays_on_same_revision(self):
        from capacity import ProviderPaused
        rev = 'd'*40
        candidates = {'revision':rev, 'names':['review','field','paired']}
        with patch('model_session.name', 'codex'), patch('engine.probe_provider') as probe, \
                patch('live.session.unlock'), patch('live.session.close') as close, \
                patch('frontier.autonomous', return_value=candidates) as pick, \
                patch('live.Station') as station, patch('builtins.print'):
            probe.side_effect = ProviderPaused(1, 'authentication')
            with self.assertRaises(ProviderPaused):
                main(['--auto','2'])
            self.assertEqual(pick.call_count, 1)
            self.assertFalse(pick.call_args.kwargs.get('apply'))
            close.assert_called_once()
            station.assert_not_called()
            probe.side_effect = None
            station.return_value.cache = None
            station.return_value.run.return_value = dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(main(['--auto','2','--workers',str(LIMIT),'--topic','M1-CI']), 0)
            self.assertEqual(pick.call_args.kwargs['revision'], rev)
            self.assertTrue(pick.call_args.kwargs['apply'])
            self.assertEqual(pick.call_args.kwargs['workers'], LIMIT)
            self.assertEqual(tuple(pick.call_args.kwargs['topics']), ('M1-CI',))
            self.assertEqual(station.return_value.run.call_args.args[0], candidates['names'])
            self.assertIs(station.return_value.run.call_args.kwargs['initial'], candidates)

class PendingReviewsTests(unittest.TestCase):
    def test_cannot_mix_with_expanding_or_unpausing_options(self):
        with patch('live.session.unlock') as unlock, patch('sys.stderr'):
            for flags in [['--resume'], ['--discover'], ['manual'], ['--frontier','1'], ['--width','10'],
                          ['--refill','1'], ['--settings'], ['--feed'], ['--retire-settled']]:
                with self.subTest(flags=flags), self.assertRaises(SystemExit):
                    main(['--pending-reviews','1',*flags])
        unlock.assert_not_called()

    def test_only_selected_reviews_are_attached(self):
        answer={'revision':'a'*40,'reviews':['assess-01'],'deferred_space':[]}
        with patch('frontier.pending_reviews',return_value=answer) as pick, patch('engine.probe_provider'), patch('live.session.unlock'), \
                patch('agents.git',side_effect=['a'*40,'']),patch('live.session.close') as finish, \
                patch('live.Station') as station,patch('builtins.print'):
            station.return_value.cache=None
            run=station.return_value.run
            run.return_value=dict(batches={},errors={},waiting={},timed_out=False,finished=True)
            self.assertEqual(main(['--pending-reviews','1','--topic','M1-CI','--seconds','60']),0)
            pick.assert_called_once_with(groups=1,topics=['M1-CI'])
            run.assert_called_once_with(['assess-01'],discover=False,resume=False,router=None,seconds=60,publish=None)
            finish.assert_called_once()

    def test_head_change_at_prompt_stops_without_dispatch(self):
        from graph import Halt
        with patch('frontier.pending_reviews',return_value={'revision':'a'*40,'reviews':['assess-01']}), \
                patch('engine.probe_provider'),patch('live.session.unlock'),patch('agents.git',return_value='b'*40), \
                patch('live.session.close') as finish,patch('live.Station') as station,patch('builtins.print'):
            with self.assertRaises(Halt):main(['--pending-reviews','1'])
            station.assert_not_called()
            finish.assert_called_once()
