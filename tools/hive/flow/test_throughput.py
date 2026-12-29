"""Revision-scoped counters from offline queue snapshots."""
from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import cli
from capacity import ProviderPaused, ProviderWindow
from graph import Action, Flow, Halt, Result, Spec, identity
from ledger import timing
import throughput

REV = 'a' * 40
OTHER = 'b' * 40
PRIVATE = 'private-reply-or-token'


class ThroughputTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.db = Path(temp.name) / 'queue.db'
        self.window = ProviderWindow(temp.name)
        self.enterContext(patch.object(cli, 'DB', self.db))
        self.clock = self.enterContext(patch('ready.time.time', return_value=100))

    def group(self, name, *roles, revision=REV):
        actions = {r: Action(lambda _: Result({}), remote=r in ('develop', 'review')) for r in roles}
        flow = Flow(self.db, name, revision, OTHER, actions, lease=10, window=self.window)
        flow.add([Spec('n'+str(i), role) for i, role in enumerate(roles)])
        return flow

    def run_cli(self, *args):
        output = StringIO()
        with redirect_stdout(output):
            self.assertEqual(cli.main(['throughput', *args]), 0)
        self.assertNotIn(PRIVATE, output.getvalue())
        return output.getvalue()

    def test_live_auto_reads_the_reserved_groups_and_actual_refill(self):
        import live
        for name in ('field', 'review', 'later', 'unrelated'):
            self.group(name, 'assess')
        self.group('old', 'assess', revision=OTHER)
        expected = self.read('field', 'review', 'later')
        preview = dict(revision=REV, names=['unrelated'])
        reserved = dict(revision=REV, names=['field', 'review'])
        batches = {name: dict(stage='running', counts={'ready': 1})
                   for name in ('review', 'field', 'later')}
        with patch('live.session.unlock'), patch('live.session.close') as close, patch('engine.probe_provider'), \
                patch('frontier.autonomous', side_effect=[preview, reserved]), patch('live.Station') as station, \
                patch('refill.Pipeline') as refill, patch('throughput.git', side_effect=AssertionError):
            refill.return_value.reports = [dict(names=['later'])]
            station.return_value.registry.db = self.db
            station.return_value.cache = None
            station.return_value.run.return_value = dict(finished=False, batches=batches, errors={},
                                                         waiting={}, timed_out=True)
            out = StringIO()
            with redirect_stdout(out):
                self.assertEqual(live.main(['--auto', '2', '--refill', '1', '--throughput']), 1)
            close.assert_called_once()
        lines = [line for line in out.getvalue().splitlines() if line.startswith('throughput ')]
        self.assertEqual(len(lines), 1)
        self.assertEqual(json.loads(lines[0].split(' ', 1)[1]), expected)
        self.assertIsNone(expected['leases']['observed'])
        self.assertNotIn('later', lines[0])

    def test_live_summary_never_falls_back_to_the_whole_revision(self):
        import live
        self.group('field', 'measure')
        self.group('other', 'measure', revision=OTHER)
        for scheduled, attached in ((['field'], []), (['field', 'missing'], ['field']),
                                    (['field'], ['field', 'other']), (['other'], ['other'])):
            with self.subTest(scheduled=scheduled, attached=attached):
                plan = dict(revision=REV, names=scheduled)
                with self.assertRaises(live.Halt):
                    live.auto_throughput(self.db, plan, None, dict.fromkeys(attached))

    def test_live_summary_rejects_a_missing_refill_and_sanitizes_queue_errors(self):
        import live
        from types import SimpleNamespace
        plan = dict(revision=REV, names=['field'])
        extra = SimpleNamespace(reports=[dict(names=['later'])])
        self.group('field', 'measure')
        with self.assertRaises(live.Halt):
            live.auto_throughput(self.db, plan, extra, {'field': {}})
        with patch('live.session.unlock'), patch('live.session.close') as close, patch('engine.probe_provider'), \
                patch('frontier.autonomous', return_value=plan), patch('live.Station') as station, \
                patch('throughput.report', side_effect=OSError(PRIVATE)) as report:
            station.return_value.registry.db = self.db
            station.return_value.cache = None
            station.return_value.run.return_value = dict(
                finished=True, batches={'field': dict(stage='done', counts={'done': 1})},
                errors={}, waiting={}, timed_out=False)
            out = StringIO()
            with redirect_stdout(out):
                self.assertEqual(live.main(['--auto', '1']), 0)
                report.assert_not_called()
                self.assertEqual(live.main(['--auto', '1', '--throughput']), 1)
            self.assertEqual(close.call_count, 2)
        self.assertIn('throughput unavailable', out.getvalue())
        self.assertNotIn(PRIVATE, out.getvalue())

    def read(self, *runs):
        args = [arg for run in runs for arg in ('--run', run)]
        return json.loads(self.run_cli('--revision', REV, '--json', *args))

    def test_tokens_require_matching_registration_and_include_short_and_retried_work(self):
        self.group(PRIVATE, 'review')
        self.group('second', 'develop')
        self.group('old', 'review', revision=OTHER)
        counts = dict(input_tokens=12, cached_input_tokens=3, output_tokens=2)
        call = dict(begin=99.9, end=100, slot=0, provider='Codex CLI', outcome='json', task=PRIVATE,
                    tokens=counts, flow_scope=identity([REV, PRIVATE]))
        rows = [call, dict(call, outcome='invalid'), dict(call, begin=98, end=99, outcome='timeout', tokens=None),
                dict(call, tokens=dict(counts, input_tokens=False)), dict(call, provider='OpenCode'),
                dict(call, flow_scope=identity([OTHER, PRIVATE])), dict(call, flow_scope=identity([OTHER, 'old'])),
                dict(call, flow_scope=identity([REV, 'second'])), dict(call, flow_scope=[PRIVATE]),
                dict(call, begin=100.9, end=101), dict(call, begin=101), dict(call, slot=False)]
        path = self.db.parent / 'usage.jsonl'
        before = ('\n'.join(map(json.dumps, rows))).encode() + b'\n{\xff'
        path.write_bytes(before)
        selected = self.read(PRIVATE, PRIVATE)['codex_tokens']
        self.assertEqual(selected, dict(measured=2, missing=2, totals=dict(
            input_tokens=24, cached_input_tokens=6, output_tokens=4, total_tokens=28)))
        self.assertEqual(self.read()['codex_tokens']['totals']['total_tokens'], 42)
        self.assertEqual(throughput.report(self.db, OTHER)['codex_tokens']['measured'], 1)
        self.assertEqual(timing(path)['calls'], 1)
        rendered = self.run_cli('--revision', REV, '--run', PRIVATE)
        self.assertIn('输入 24（含缓存 6）', rendered)
        self.assertIn('合计 28', rendered)
        self.assertEqual(path.read_bytes(), before)

    def test_only_registered_codex_durations_contribute_to_the_selected_distribution(self):
        self.group('work', 'develop')
        self.group('other', 'review')
        call = dict(begin=0, end=100, slot=0, provider='Codex CLI', outcome='json', flow_scope=identity([REV, 'work']))
        rows = [dict(call, end=i, slot=i, outcome=PRIVATE) for i in range(1, 21)]
        rows.extend([dict(call, begin=20, end=22), dict(call, begin=99.9),
                     dict(call, outcome='deferred'), dict(call, provider='OpenCode'),
                     dict(call, flow_scope=identity([REV, 'other'])), dict(call, flow_scope=identity([OTHER, 'work']))])
        path = self.db.parent / 'usage.jsonl'
        path.write_text('\n'.join(map(json.dumps, rows)))
        stats = self.read('work', 'work')
        self.assertEqual(stats['codex_calls'], dict(count=21, peak=20, p50_seconds=10, p95_seconds=19,
                                                    longest_seconds=20))
        self.assertEqual(stats['codex_tokens']['missing'], 22)
        self.assertNotIn(PRIVATE, json.dumps(stats))
        self.assertIn('P95 19.0 秒 · 最长 20.0 秒', throughput.render(stats))
        self.assertEqual(self.read()['codex_calls']['longest_seconds'], 100)
        with patch('throughput.recorded_calls', side_effect=PermissionError(PRIVATE)):
            self.assertIsNone(self.read()['codex_calls'])

    def test_unscoped_or_unreadable_usage_never_becomes_a_measurement(self):
        self.group('only', 'review')
        path = self.db.parent / 'usage.jsonl'
        none = dict(measured=0, missing=0, totals=None)
        self.assertEqual(self.read()['codex_tokens'], none)
        call = dict(begin=80, end=85, slot=0, provider='Codex CLI', outcome='json', task='only/review')
        path.write_text(json.dumps(call) + '\n' + json.dumps(dict(call, outcome='deferred')))
        self.assertEqual(timing(path)['codex_tokens'], dict(none, missing=1))
        self.assertEqual(self.read('only')['codex_tokens'], none)
        zeros = dict(input_tokens=0, cached_input_tokens=0, output_tokens=0)
        path.write_text(json.dumps(dict(call, flow_scope=identity([REV, 'only']), tokens=zeros)))
        self.assertEqual(self.read('only')['codex_tokens'],
                         dict(measured=1, missing=0, totals=dict(zeros, total_tokens=0)))
        with patch('throughput.recorded_calls', side_effect=PermissionError(PRIVATE)):
            self.assertEqual(self.read()['codex_tokens'], none)

    def test_single_implementation_compares_timed_codex_calls_in_start_order(self):
        cli.Registry(self.db).put(cli.Plan('work', REV, 'develop', base=OTHER, topics=['M4-UX'], contract='c'*64))
        self.group('work', 'develop')
        call = dict(provider='Codex CLI', slot=0, model=PRIVATE, outcome='json', flow_scope=identity([REV, 'work']))
        rows = [dict(call, begin=a, end=b, slot=i) for i, (a, b) in enumerate(
            [(6, 17.7), (5, 9), (5, 7), (4, 12.9), (3, 3.2), (2, 12)])]
        rows[0]['outcome'] = 'error'
        rows[2]['outcome'] = PRIVATE
        early = dict(call, begin=0, end=80)
        rows.extend([dict(early, provider='OpenCode'), dict(early, outcome='deferred'),
                     dict(early, flow_scope=identity([OTHER, 'work'])), dict(early, slot=False),
                     dict(early, end=.1, tokens=dict(input_tokens=5, cached_input_tokens=1, output_tokens=2))])
        path = self.db.parent / 'usage.jsonl'
        path.write_text('\n'.join(map(json.dumps, rows)))
        with patch.object(throughput, 'LIMIT', 4), \
                patch.object(throughput, 'recorded_calls', wraps=throughput.recorded_calls) as receipts:
            result = self.read()
            receipts.assert_called_once()
        calls = result['codex_calls']
        self.assertEqual(calls['by_start_order'], dict(
            first=dict(count=4, p50_seconds=4, p95_seconds=10, longest_seconds=10),
            later=dict(count=2, p50_seconds=2, p95_seconds=11.7, longest_seconds=11.7)))
        self.assertEqual((calls['count'], calls['peak'], calls['p50_seconds']), (6, 5, 4))
        self.assertEqual(result['codex_tokens'], dict(measured=1, missing=6, totals=dict(
            input_tokens=5, cached_input_tokens=1, output_tokens=2, total_tokens=7)))
        rendered = throughput.render(result)
        self.assertIn('按调用开始时间排序，含重试', rendered)
        self.assertIn('后续 2 次 · P50 2.0 秒 · P95 11.7 秒', rendered)
        self.assertNotIn(PRIVATE, rendered)

        read = throughput.recorded_calls
        def interrupted(*args, **kwargs):
            yield from read(*args, **kwargs)
            raise PermissionError(PRIVATE)
        with patch.object(throughput, 'LIMIT', 4), patch.object(throughput, 'recorded_calls', interrupted):
            partial = self.read()
        self.assertIsNone(partial['codex_calls'])
        self.assertEqual(partial['codex_tokens'], dict(measured=0, missing=0, totals=None))

    def test_start_order_requires_one_registered_implementation_above_the_base(self):
        registry = cli.Registry(self.db)
        for name, mode in [('work', 'develop'), ('proposal', 'proposals')]:
            registry.put(cli.Plan(name, REV, mode, base=OTHER, topics=['M4-UX'], contract='c'*64,
                                  observation='source' if mode == 'proposals' else ''))
            self.group(name, 'develop')
        unregistered = self.group('other', 'develop')
        Flow(self.db, 'empty', REV, OTHER, {'develop': Action(None)}, window=self.window)
        call = dict(provider='Codex CLI', slot=0, outcome='json', begin=1, end=2)
        path = self.db.parent / 'usage.jsonl'
        rows = [dict(call, flow_scope=identity([REV, name])) for name in ('work', 'proposal', 'other')
                for _ in range(throughput.LIMIT)]
        path.write_text('\n'.join(map(json.dumps, rows)))
        self.assertNotIn('by_start_order', self.read('work')['codex_calls'])
        path.write_text('\n'.join(map(json.dumps, rows + rows)))
        self.assertIn('by_start_order', self.read('work', 'work')['codex_calls'])
        for runs in ((), ('work', 'other'), ('work', 'empty'), ('proposal',), ('other',)):
            with self.subTest(runs=runs):
                self.assertNotIn('by_start_order', self.read(*runs)['codex_calls'])
        with unregistered.transaction() as c:
            c.execute("UPDATE flow_plan SET stamp='changed' WHERE name='work'")
        self.assertEqual(self.read('work')['codex_calls'], dict(count=2*throughput.LIMIT, peak=2*throughput.LIMIT,
            p50_seconds=1, p95_seconds=1, longest_seconds=1))

    def test_identical_roles_split_by_actual_claim_and_share_one_window(self):
        model = self.group(PRIVATE, 'review', 'review')
        local = Flow(self.db, 'local', REV, OTHER, {'review': Action(lambda _: Result({}))}, window=self.window)
        local.add([Spec('x', 'review'), Spec('y', 'review')])
        first, second = model.claim_many(2)
        self.clock.return_value = 102
        x = local.claim()
        self.assertEqual(self.read()['leases']['active_by_kind'], dict(model=2, non_model=1))
        self.assertIsNone(self.read()['leases']['model_time'])
        self.clock.return_value = 103
        model.finish(first, Result({}))
        self.clock.return_value = 104
        y = local.claim()
        self.clock.return_value = 105
        model.finish(second, Result({}))
        self.clock.return_value = 108
        for claim in (x, y):
            local.finish(claim, Result({}))
        with model.transaction() as c:
            self.assertEqual(c.execute('SELECT count(*) FROM flow_remote').fetchone()[0], 0)
            self.assertEqual({note for note, in c.execute("SELECT note FROM event WHERE state='running'")}, {'review'})
        leases = self.read(PRIVATE, 'local', PRIVATE)['leases']
        self.assertEqual((leases['peak'], leases['observed']['mean_active']), (3, 2.25))
        self.assertEqual(leases['observed_by_kind'], dict(model=dict(peak=2, mean_active=1),
                                                         non_model=dict(peak=2, mean_active=1.25)))
        self.assertEqual(self.read(PRIVATE)['leases']['observed_by_kind']['model'], dict(peak=2, mean_active=1.6))
        self.assertEqual(self.read('local')['leases']['observed_by_kind']['model'], dict(peak=0, mean_active=0))
        self.assertEqual(leases['model_time'], dict(first_delay_seconds=0, active_seconds=5, parallel_seconds=3,
                                                   mixed_seconds=3, at_limit_seconds=0))
        self.assertEqual(leases['dispatch_time']['single_lease_tail_seconds'], 0)
        self.assertEqual(self.read('local')['leases']['model_time'],
                         dict(first_delay_seconds=None, active_seconds=0, parallel_seconds=0,
                              mixed_seconds=0, at_limit_seconds=0))
        self.assertEqual(self.read(PRIVATE)['leases']['model_time']['mixed_seconds'], 0)
        text = self.run_cli('--revision', REV)
        self.assertIn('模型租约峰值 2', text)
        self.assertIn('非模型租约峰值 2', text)
        self.assertIn('模型并发 3.00 秒', text)

    def test_model_wall_time_counts_overlaps_once_and_includes_local_lead_in(self):
        local = self.group('local', 'measure')
        models = self.group('models', 'review', 'develop')
        case = local.claim()
        self.clock.return_value = 103
        first, second = models.claim_many(2)
        self.clock.return_value = 104
        local.finish(case, Result({}))
        self.clock.return_value = 106
        models.finish(first, Result({}))
        self.clock.return_value = 108
        models.finish(second, Result({}))
        before = self.db.read_bytes()
        with patch.object(throughput, 'LIMIT', 2):
            time = self.read()['leases']['model_time']
            self.assertEqual(time, dict(first_delay_seconds=3, active_seconds=5, parallel_seconds=3,
                                        mixed_seconds=1, at_limit_seconds=3))
            self.assertEqual(self.read('models')['leases']['model_time']['first_delay_seconds'], 0)
            self.assertEqual(self.read()['leases']['above_base_seconds'], 0)
        with patch.object(throughput,'LIMIT',1):
            report=self.read()
            self.assertEqual(report['leases']['above_base_seconds'],3)
            self.assertEqual(report['leases']['model_time']['at_limit_seconds'],5)
            self.assertIn('超出基础并发 3.00 秒',throughput.render(report))
            self.assertIn('按剩余资源调节上限',throughput.render(report))
            report['leases']['adaptive_max'] = 64
            self.assertIn('自动扩容上限 64',throughput.render(report))
            del report['leases']['above_base_seconds']
            del report['leases']['adaptive_max']
            legacy=throughput.render(report)
            self.assertNotIn('超出基础并发',legacy)
            self.assertNotIn('自动扩容上限',legacy)
        self.assertEqual(self.db.read_bytes(), before)

    def test_instant_model_lease_records_start_but_no_busy_time(self):
        other = self.group('local', 'measure')
        work = self.group('work', 'review')
        local = other.claim()
        self.clock.return_value = 102
        item = work.claim()
        work.finish(item, Result({}))
        self.clock.return_value = 105
        other.finish(local, Result({}))
        self.assertEqual(self.read()['leases']['model_time'],
                         dict(first_delay_seconds=2, active_seconds=0, parallel_seconds=0,
                              mixed_seconds=0, at_limit_seconds=0))
        self.assertIsNone(self.read('work')['leases']['model_time'])

    def test_two_back_to_back_model_leases_do_not_overlap(self):
        work = self.group('work', 'review', 'develop')
        first = work.claim()
        self.clock.return_value = 103
        work.finish(first, Result({}))
        second = work.claim()
        self.clock.return_value = 107
        work.finish(second, Result({}))
        self.assertEqual(self.read()['leases']['model_time'],
                         dict(first_delay_seconds=0, active_seconds=7, parallel_seconds=0,
                              mixed_seconds=0, at_limit_seconds=0))

    def test_dispatch_uses_last_distinct_claim_and_only_prior_model_saturation(self):
        models = self.group('models', 'review', 'develop')
        local = self.group('local', 'measure')
        a, b = models.claim_many(2)
        self.clock.return_value = 102
        check = local.claim()
        # Duplicate running while still held is not another dispatch.
        with local.transaction() as c:
            c.execute("INSERT INTO event VALUES (103,'local:n0',1,'running','')")
        self.clock.return_value = 104
        models.finish(a, Result({}))
        self.clock.return_value = 105
        local.finish(check, Result({}))
        self.clock.return_value = 107
        models.finish(b, Result({}))
        before = self.db.read_bytes()
        with patch.object(throughput, 'LIMIT', 2):
            with patch.object(throughput, 'lease_history', wraps=throughput.lease_history) as replay:
                report = self.read('models', 'local', 'local')
                replay.assert_called_once()
            self.assertEqual(report['leases']['model_time']['at_limit_seconds'], 4)
            self.assertEqual(report['leases']['dispatch_time'], dict(
                first_to_last_claim_seconds=2, after_last_claim_seconds=5,
                single_lease_tail_seconds=2, model_at_limit_before_last_claim_seconds=2))
            for name, duration in [('models', 7), ('local', 3)]:
                self.assertEqual(self.read(name)['leases']['dispatch_time'], dict(
                    first_to_last_claim_seconds=0, after_last_claim_seconds=duration,
                    single_lease_tail_seconds=3, model_at_limit_before_last_claim_seconds=0))
        text = throughput.render(report)
        self.assertIn('末次领取至末事件 5.00 秒', text)
        self.assertIn('末次领取前模型达到或超过基础并发 2.00 秒', text)
        self.assertIn('依赖', text)
        del report['leases']['dispatch_time']
        self.assertNotIn('末次领取', throughput.render(report))
        self.assertEqual(self.db.read_bytes(), before)

    def test_last_child_is_the_single_tail_even_when_parent_completes_later(self):
        actions = dict(measure=Action(None, children=('linux',)), linux=Action(None))
        group = Flow(self.db, 'split', REV, OTHER, actions, window=self.window)
        group.add([Spec('source', 'measure')])
        group.finish(group.claim(), Result({}, [Spec('supplement', 'linux')]))
        self.clock.return_value = 102
        child = group.claim()
        self.clock.return_value = 107
        group.finish(child, Result({}))
        self.clock.return_value = 108
        self.assertIsNone(group.claim())
        leases = self.read('split')['leases']
        self.assertEqual(leases['dispatch_time']['single_lease_tail_seconds'], 5)
        self.assertEqual(leases['dispatch_time']['first_to_last_claim_seconds'], 2)
        self.assertEqual(leases['dispatch_time']['after_last_claim_seconds'], 6)
        self.assertEqual(leases['observed']['gap_seconds'], 3)

    def test_legacy_or_misaligned_marker_never_infers_history_from_roles(self):
        old = self.group('old', 'review')
        claim = old.claim()
        self.clock.return_value = 102
        old.finish(claim, Result({}))
        with old.transaction() as c:
            c.execute('DROP TABLE IF EXISTS flow_lease_kind')
        before = self.db.read_bytes()
        legacy = self.read()['leases']
        self.assertIsNone(legacy['observed_by_kind'])
        self.assertIsNone(legacy['model_time'])
        self.assertEqual(legacy['dispatch_time'], dict(
            first_to_last_claim_seconds=0, after_last_claim_seconds=2,
            single_lease_tail_seconds=2, model_at_limit_before_last_claim_seconds=None))
        self.assertNotIn('末次领取前模型', self.run_cli('--revision', REV))
        self.assertEqual(legacy['observed']['mean_active'], 1)
        self.assertEqual(self.db.read_bytes(), before)
        new = self.group('new', 'develop')
        claim = new.claim()
        self.clock.return_value = 105
        new.finish(claim, Result({}))
        self.assertIsNone(self.read()['leases']['observed_by_kind'])
        self.assertEqual(self.read('new')['leases']['observed_by_kind']['model']['peak'], 1)
        with new.transaction() as c:
            c.execute('UPDATE flow_lease_kind SET at=at+1')
        self.assertIsNone(self.read('new')['leases']['observed_by_kind'])
        self.assertIsNone(self.read('new')['leases']['dispatch_time']['model_at_limit_before_last_claim_seconds'])
        self.assertEqual(self.read('new')['leases']['observed']['mean_active'], 1)

    def test_exact_selection_scopes_every_counter_and_hides_names(self):
        self.field()
        one = self.group(PRIVATE, 'review')
        two = self.group('two', 'develop')
        other = self.group('external', 'review', 'review')
        other.claim_many(2)
        self.clock.return_value = 105
        a = one.claim()
        self.clock.return_value = 106
        b = two.claim()
        self.assertEqual(self.read(PRIVATE)['leases']['active'], 1)
        self.assertEqual(self.read()['leases']['active'], 4)
        self.clock.return_value = 108
        one.finish(a, Result(dict(opinion=dict(decision='hold', finding=PRIVATE))))
        self.clock.return_value = 109
        two.finish(b, Result(dict(opinion=dict(decision='exercise'))))
        before = self.db.read_bytes()
        data = self.read('checks', PRIVATE, 'two', PRIVATE)
        self.assertEqual(data, self.read('two', 'checks', PRIVATE))
        self.assertEqual((data['groups'], data['nodes'], data['attempts']), (3, 6, 6))
        self.assertEqual(data['events'], dict(count=18, seconds=9))
        self.assertEqual(data['regression']['scenarios_per_minute'], 20)
        self.assertEqual(data['opinions']['independent'], 1)
        self.assertEqual((data['leases']['peak'], data['leases']['active']), (2, 0))
        self.assertEqual(data['leases']['observed'],
                         dict(seconds=9, gap_seconds=5, mean_active=0.67, nodes_per_minute=40))
        self.assertEqual(data['leases']['observed_by_kind'], dict(model=dict(peak=2, mean_active=0.67),
                                                                 non_model=dict(peak=1, mean_active=0)))
        self.assertIn('空档', self.run_cli('--revision', REV, '--run', PRIVATE))
        self.assertEqual(self.db.read_bytes(), before)

    def test_unknown_foreign_and_invalid_selectors_do_not_widen_scope(self):
        with self.assertRaises(Halt):
            self.read('missing')
        self.assertFalse(self.db.exists())
        self.group('known', 'review')
        self.group('foreign', 'review', revision=OTHER)
        for name in ('missing', 'foreign', '', '*', 'known,foreign', '../'+PRIVATE):
            with self.subTest(name=name), self.assertRaises(ValueError) as caught:
                self.read('known', name)
            self.assertNotIn(PRIVATE, str(caught.exception))

    def test_empty_and_unfinished_groups_are_not_complete_windows(self):
        self.field()
        self.group('empty')
        live = self.group('live', 'review')
        self.assertEqual(self.read('empty')['queue'], 'empty')
        self.clock.return_value = 105
        claim = live.claim()
        self.clock.return_value = 106
        self.assertIsNone(self.read('checks', 'live')['leases']['observed'])
        live.finish(claim, Result({}))
        self.assertIsNotNone(self.read('checks', 'live')['leases']['observed'])
        mixed = self.read('checks', 'live', 'empty')
        self.assertIsNone(mixed['leases']['observed'])
        self.assertIsNone(mixed['leases']['dispatch_time'])
        self.assertIsNone(mixed['regression']['scenarios_per_minute'])
        self.assertIsNone(self.read('checks')['leases']['observed'])

    def test_original_rate_includes_waiting_before_an_instant_lease_window(self):
        flow = self.field()
        with flow.transaction() as c:
            c.execute("UPDATE event SET at=90 WHERE state='ready'")
        data = self.read()
        self.assertEqual(data['events']['seconds'], 10)
        self.assertEqual(data['regression']['scenarios_per_minute'], 18)
        self.assertIsNone(data['leases']['observed'])

    def test_only_decision_presence_is_projected_from_a_model_result(self):
        work = self.group('work', 'develop', 'review', 'refute')
        for decision in ('proceed', '\u3000\n\u00a0', ['hold']):
            work.finish(work.claim(), Result(dict(opinion=dict(decision=decision, finding=PRIVATE))))
        with patch.object(throughput.json, 'loads', wraps=json.loads) as parse:
            result = throughput.report(self.db, REV, runs=['work'])
        self.assertEqual(result['opinions']['total'], 1)
        self.assertNotIn(PRIVATE, str(parse.call_args_list))

    def test_retry_and_duplicate_running_do_not_double_count(self):
        flow = self.group('one', 'review')
        first = flow.claim()
        self.clock.return_value = 101
        with flow.transaction() as c:
            c.execute("INSERT INTO event VALUES (101,'one:n0',1,'running','')")
        self.clock.return_value = 102
        flow.finish(first, {}, False)
        self.clock.return_value = 105
        second = flow.claim()
        with flow.transaction() as c:
            c.execute("INSERT INTO event VALUES (106,'one:n0',1,'ready','')")
        self.clock.return_value = 110
        flow.finish(second, Result({}))
        report = self.read('one')
        self.assertEqual((report['leases']['peak'], report['retries']), (1, 1))
        self.assertEqual(report['leases']['observed'],
                         dict(seconds=10, gap_seconds=3, mean_active=0.7, nodes_per_minute=6))
        self.assertEqual(report['leases']['observed_by_kind']['model'], dict(peak=1, mean_active=0.7))
        self.assertEqual(report['leases']['dispatch_time'], dict(
            first_to_last_claim_seconds=5, after_last_claim_seconds=5,
            single_lease_tail_seconds=5, model_at_limit_before_last_claim_seconds=0))
        self.assertEqual(report['leases']['model_time'], dict(first_delay_seconds=0, active_seconds=7,
                                                              parallel_seconds=0, mixed_seconds=0, at_limit_seconds=0))

    def test_unordered_missing_or_incomplete_events_have_no_window(self):
        self.field()
        group = self.group('last', 'review')
        claim = group.claim()
        self.clock.return_value = 106
        group.finish(claim, Result({}))
        for value in (99, None, float('inf')):
            with self.subTest(at=value):
                with group.transaction() as c:
                    c.execute("UPDATE event SET at=? WHERE id='last:n0' AND state='running'", (value,))
                data = self.read()
                self.assertIsNone(data['leases']['observed'])
                self.assertIsNone(data['leases']['observed_by_kind'])
                self.assertIsNone(data['leases']['model_time'])
                self.assertIsNone(data['leases']['dispatch_time'])
                self.assertIsNone(data['regression']['scenarios_per_minute'])
        with group.transaction() as c:
            c.execute("DELETE FROM event WHERE id='last:n0' AND state='running'")
        self.assertIsNone(self.read()['leases']['observed'])
        self.assertIsNone(self.read()['leases']['observed_by_kind'])

    def test_no_database_no_creation_and_no_git_expressions(self):
        with patch.object(throughput, 'git', return_value=REV) as git:
            data = json.loads(self.run_cli('--json'))
            git.assert_called_once_with(throughput.N, 'rev-parse', 'HEAD')
            self.assertEqual((data['revision'], data['queue']), (REV, 'missing'))
            self.assertIsNone(data['regression']['scenarios_per_minute'])
            for value in ('', 'HEAD', 'HEAD~1', REV[:8], REV+'^{tree}', REV+'\n', 'g'*40):
                with self.subTest(value=value), self.assertRaises(Halt):
                    cli.main(['throughput', '--revision', value])
            self.assertEqual(git.call_count, 1)
        self.assertFalse(self.db.exists())

    def test_empty_run_and_foreign_leases_are_not_a_sample(self):
        self.group('empty')
        self.group('other', 'develop', revision=OTHER).claim()
        data = self.read()
        self.assertEqual((data['groups'], data['nodes'], data['leases']['peak']), (0, 0, 0))
        self.assertEqual(data['leases']['active'], 0)
        self.assertIsNone(data['events']['seconds'])
        self.assertIn('暂无', self.run_cli('--revision', REV))

    def test_replay_counts_concurrent_groups_only_for_one_revision(self):
        a = self.group('one', 'develop', 'measure')
        review = self.group('two', 'review')
        other = self.group('secret', 'unknown', revision=OTHER)
        first, second = a.claim_many(2)
        other.claim()
        self.clock.return_value = 105
        review.claim()
        a.pause()
        data = self.read()
        self.assertEqual(data['leases']['active_by_role'],
                         dict(development=1, verification=1, review=1, other=0))
        self.assertEqual((data['leases']['peak'], data['leases']['active']), (3, 3))
        self.clock.return_value = 110
        before = self.db.read_bytes()
        data = self.read()
        self.assertEqual(data['counts'], dict(expired=2, running=1))
        self.assertEqual((data['leases']['active'], data['leases']['expired']), (1, 2))
        self.assertEqual(data['leases']['active_by_kind'], dict(model=1, non_model=0))
        self.assertIsNone(data['leases']['dispatch_time'])
        self.assertIsNone(data['leases']['observed_by_kind'])
        self.assertIsNone(self.read('one')['leases']['observed'])
        self.assertEqual(self.db.read_bytes(), before)
        self.assertNotIn(first[-1], json.dumps(data))
        self.assertNotIn(second[-1], json.dumps(data))

    def field(self):
        flow = self.group('checks', 'measure', 'measure', 'measure', 'aggregate')
        answers = []
        for key, verdict in zip(('a', 'b', 'c'), ('passed', 'skipped', 'failed')):
            answers.append(dict(case=key, platform='local', verdict=verdict, tests=3,
                                skips=int(key=='b'), exit=int(key=='c'), raw=PRIVATE))
        answers.append(dict(counts=dict(passed=1, skipped=1, failed=1), verifications=5,
                            skipped=['b'], failed=['c'], recovered=0))
        for value in answers:
            flow.finish(flow.claim(), Result(value))
        return flow

    def test_instant_or_incomplete_samples_do_not_extrapolate(self):
        self.field()
        data = self.read()
        self.assertEqual(data['events']['seconds'], 0)
        self.assertIsNone(data['regression']['scenarios_per_minute'])
        self.clock.return_value = 180
        self.group('next', 'measure', 'aggregate')
        data = self.read()
        self.assertEqual(data['counts'], dict(done=4, ready=2))
        self.assertEqual(data['regression']['scenarios'], 3)
        self.assertIsNone(data['regression']['scenarios_per_minute'])

    def test_one_retry_and_independent_opinions_are_not_more_tests(self):
        self.field()
        work = self.group(PRIVATE, 'develop', 'review', 'assess', 'refute', 'assign', 'challenge')
        claim = work.claim()
        work.finish(claim, {'reason': PRIVATE}, False)
        self.clock.return_value = 220
        for _ in range(6):
            work.finish(work.claim(), Result(dict(opinion=dict(decision='exercise', finding=PRIVATE))))
        self.clock.return_value = 300
        foreign = self.group('unrelated', 'review', revision=OTHER)
        foreign.finish(foreign.claim(), Result(dict(opinion=dict(decision='exercise'))))
        data = self.read()
        self.assertEqual((data['nodes'], data['attempts'], data['retries']), (10, 11, 1))
        self.assertEqual(data['events']['seconds'], 120)
        self.assertEqual(data['regression']['scenarios_per_minute'], 1.5)
        self.assertEqual(data['regression']['checks'], 5)
        self.assertEqual(data['regression']['counts'], dict(passed=1, skipped=1, failed=1))
        self.assertEqual((data['opinions']['total'], data['opinions']['independent']), (6, 3))
        self.assertIn('产品验收', self.run_cli('--revision', REV))

    def test_inconsistent_or_non_regression_summary_is_never_green(self):
        flow = self.field()
        control = self.group('control', 'aggregate')
        control.finish(control.claim(), Result(dict(counts=dict(passed=7), verifications=900)))
        with flow.transaction() as c:
            c.execute("UPDATE job SET result=? WHERE id='checks:n0'",
                      (json.dumps(dict(case='a', platform='local', tests=True, skips=0, exit=0,
                                       verdict='passed', raw=PRIVATE)),))
        data = self.read()
        self.assertEqual(data['regression']['scenarios'], 0)
        self.assertEqual(data['regression']['invalid_groups'], 1)
        self.assertIsNone(data['regression']['scenarios_per_minute'])

    def test_linux_replaces_only_the_corresponding_skip_and_never_counts_it_twice(self):
        actions = dict(measure=Action(None, children=('linux',)), linux=Action(None), aggregate=Action(None))
        group = Flow(self.db, 'retry', REV, OTHER, actions, window=self.window)
        group.add([Spec('source', 'measure'), Spec('summary', 'aggregate', after=('source',))])
        local = dict(case='a', path='test_a.py', task='A', platform='local', exit=0,
                     verdict='skipped', tests=4, skips=1)
        group.finish(group.claim(), Result(local, [Spec('supplement', 'linux')]))
        self.assertEqual(self.read()['regression']['scenarios'], 0)
        self.clock.return_value = 160
        remote = dict(local, verdict='passed', platform='linux', skips=0)
        group.finish(group.claim(), Result(remote))
        total = dict(counts=dict(passed=1), verifications=4, skipped=[], failed=[], recovered=1)
        group.finish(group.claim(), Result(total))
        sample = self.read()
        self.assertEqual(sample['leases']['observed']['gap_seconds'], 60)
        self.assertEqual(sample['leases']['dispatch_time'], dict(
            first_to_last_claim_seconds=60, after_last_claim_seconds=0,
            single_lease_tail_seconds=0, model_at_limit_before_last_claim_seconds=0))
        data = sample['regression']
        self.assertEqual((data['scenarios'], data['checks'], data['scenarios_per_minute']), (1, 4, 1))
        for bad in (dict(remote, task='B'), dict(remote, path='private.py'), {}, 'broken'):
            with self.subTest(bad=bad):
                with group.transaction() as c:
                    c.execute("UPDATE job SET result=? WHERE role='linux'", (json.dumps(bad),))
                self.assertEqual(self.read()['regression']['invalid_groups'], 1)

    def test_released_unstarted_claim_does_not_consume_a_retry_or_create_two_opinions(self):
        flow = self.group('deferred', 'review')
        first = flow.claim()
        self.clock.return_value = 101
        self.assertTrue(flow.defer(first, ProviderPaused(100, shared=True)))
        self.clock.return_value = 103
        claim = flow.claim()
        self.assertEqual(self.read()['opinions']['total'], 0)
        self.clock.return_value = 105
        self.assertTrue(flow.finish(claim, Result(dict(opinion=dict(decision='exercise', finding=PRIVATE)))))
        data = self.read()
        self.assertEqual((data['attempts'], data['retries'], data['leases']['peak']), (1, 0, 1))
        self.assertEqual(data['leases']['observed_by_kind']['model'], dict(peak=1, mean_active=0.6))
        self.assertEqual(data['leases']['dispatch_time'], dict(
            first_to_last_claim_seconds=3, after_last_claim_seconds=2,
            single_lease_tail_seconds=2, model_at_limit_before_last_claim_seconds=0))
        with flow.transaction() as c:
            self.assertEqual([tuple(row) for row in c.execute("""SELECT e.attempt,k.remote FROM event e
                    JOIN flow_lease_kind k ON e.rowid=k.event_row AND e.at=k.at""")], [(1,1),(1,1)])
        self.assertEqual((data['opinions']['total'], data['opinions']['independent']), (1, 1))
        self.assertIsNone(data['regression']['scenarios_per_minute'])
