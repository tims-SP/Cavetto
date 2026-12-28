"""Offline cgroup v2 fixtures. No scheduler, background sampler or real process data."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from load_sample import Sampler, cgroup_scopes


def write(scope, **changes):
    for name, value in changes.items():
        (scope / name.replace('_', '.')).write_text(str(value))


class Samples(unittest.TestCase):
    def setUp(self):
        tmp = self.enterContext(tempfile.TemporaryDirectory())
        self.parent = Path(tmp)
        self.leaf = self.parent / 'leaf'
        self.leaf.mkdir()
        for path in (self.parent, self.leaf):
            write(path, cpu_max='max 100000', cpu_stat='usage_usec 2000',
                  memory_max='max', memory_high='max', memory_current=8800,
                  memory_events='high 0\noom 0\noom_kill 0\nmax 44',
                  memory_stat='file 7700\nshmem 6100\nfile_dirty 100\nfile_writeback 50\n'
                              'inactive_file 600\nactive_file 1000\nslab_reclaimable 900')
        write(self.leaf, memory_max=10000)
        self.enterContext(patch('sys.platform', 'linux'))
        self.affinity = self.enterContext(patch('os.sched_getaffinity', create=True, return_value={0,1,2,3}))
        self.scopes = self.enterContext(patch('load_sample.cgroup_scopes', return_value=[self.parent, self.leaf]))
        self.sample = Sampler()

    def test_free_cores_uses_the_tightest_remaining_budget_and_forgets_stale_values(self):
        write(self.parent, cpu_max='600000 100000')
        self.assertIsNone(self.sample.read(0))
        self.assertEqual(self.sample.idle_cores, 0)
        # The leaf has four cores available, but other jobs used 4.5 of
        # the six cores in the parent. The remaining budget is 1.5.
        write(self.parent, cpu_stat='usage_usec 4502000')
        self.assertEqual(self.sample.read(1)[0], .75)
        self.assertAlmostEqual(self.sample.idle_cores, 1.5)
        write(self.parent, cpu_stat='usage_usec 8002000')
        write(self.leaf, cpu_stat='usage_usec 3002000')
        self.assertEqual(self.sample.read(2)[0], .75)
        self.assertEqual(self.sample.idle_cores, 1.)
        (self.leaf / 'cpu.stat').unlink()
        self.assertIsNone(self.sample.read(3))
        self.assertEqual(self.sample.idle_cores, 0.)

    def test_process_budget_includes_parent_current_count_and_descriptors(self):
        write(self.parent, pids_max=176, pids_current=48)
        write(self.leaf, pids_max=160, pids_current=0)
        self.assertIsNone(self.sample.read(0))
        self.assertEqual(self.sample.process_room, 2)
        self.assertEqual(self.sample.available, 2150)
        write(self.parent, pids_current=160)
        self.assertIsNotNone(self.sample.read(1))
        self.assertEqual(self.sample.process_room, 0)
        write(self.parent, pids_max='max')
        with patch('resource.getrlimit', return_value=(48, 48)), patch('os.listdir', return_value=['fd']):
            self.sample.read(2)
            self.assertEqual(self.sample.process_room, 1)
        write(self.leaf, pids_max='invalid')
        self.assertIsNone(self.sample.read(3))
        self.assertIsNotNone(self.sample.process_room)
        self.assertEqual(self.sample.available, 2150)

    def test_task_budget_counts_cli_threads_and_leaves_shared_headroom(self):
        write(self.parent, pids_max=256, pids_current=0)
        # 32 tasks stay free even during a burst. A model child alone can
        # start 35 threads before counting the supervising worker.
        for room, expected in [(32, 0), (67, 0), (79, 0), (80, 1), (127, 1), (128, 2)]:
            with self.subTest(room=room):
                write(self.leaf, pids_max=256, pids_current=256-room)
                self.sample.read(room)
                self.assertEqual(self.sample.process_room, expected)

    def test_known_constraints_survive_an_unrelated_missing_metric(self):
        write(self.leaf, memory_max='max', pids_max=128, pids_current=127)
        self.assertIsNone(self.sample.read(0))
        self.assertEqual(self.sample.process_room, 0)
        write(self.leaf, memory_max=10000, pids_current=0)
        self.assertIsNone(self.sample.read(1))
        (self.leaf/'cpu.stat').unlink()
        with patch('resource.getrlimit', return_value=(48, 48)), patch('os.listdir', return_value=['fd']):
            self.assertIsNone(self.sample.read(2))
            self.assertEqual(self.sample.process_room, 1)
            self.assertEqual(self.sample.available, 2150)
        (self.leaf/'pids.current').unlink()
        write(self.leaf, memory_events='high 0\noom 1\noom_kill 0')
        self.assertEqual(self.sample.read(3), (1., 0))
        self.assertEqual(self.sample.available, 0)

    def test_elapsed_affinity_and_only_clean_file_cache(self):
        self.assertIsNone(self.sample.read(0))
        write(self.leaf, cpu_stat='usage_usec 6002000\nuser_usec 3000000')
        # 1200 free + 600 inactive + 500 active - 150 dirty or being written.
        self.assertEqual(self.sample.read(3), (.5, 2150))
        write(self.leaf, cpu_stat='usage_usec 15002000', memory_current=9500,
              memory_stat='file 6000\nshmem 6000\ninactive_file 1000\nactive_file 3000\n'
                          'file_dirty 0\nfile_writeback 0\nslab 9000')
        self.assertEqual(self.sample.read(4), (2.25, 500))

    def test_ancestor_quota_accounts_for_siblings_and_each_memory_limit_uses_own_charge(self):
        write(self.parent, cpu_max='200000 100000', memory_max=12500, memory_high=10000,
              memory_current=9800)
        write(self.leaf, cpu_max='800000 100000')
        self.assertIsNone(self.sample.read(5))
        write(self.parent, cpu_stat='usage_usec 5402000')
        write(self.leaf, cpu_stat='usage_usec 3002000')
        self.assertEqual(self.sample.read(8), (.9, 1150))

    def test_unlimited_leaf_still_limited_by_parent_and_missing_part_fails_closed(self):
        write(self.leaf, memory_max='max')
        write(self.parent, memory_max=9900, memory_high=12000)
        self.assertIsNone(self.sample.read(0))
        self.assertEqual(self.sample.read(3), (0., 2050))
        (self.parent/'memory.high').unlink()
        write(self.leaf, memory_max=20000)
        self.assertIsNone(self.sample.read(6))
        self.assertIsNone(self.sample.read(9))

    def test_partial_memory_limits_retain_the_other_bound_without_growth(self):
        for scope in (self.parent, self.leaf):
            for key in ('memory.high', 'memory.max'):
                for bad in (None, 'broken'):
                    with self.subTest(scope=scope, key=key, bad=bad):
                        for path in (self.parent, self.leaf):
                            write(path, memory_high=20000, memory_max=20000)
                        write(scope, memory_high=9900, memory_max=9900)
                        sample = Sampler()
                        self.assertIsNone(sample.read(0))
                        self.assertEqual(sample.read(3), (0., 2050))
                        if bad is None:
                            (scope/key).unlink()
                        else:
                            (scope/key).write_text(bad)
                        for now in (6, 9):
                            self.assertIsNone(sample.read(now))
                            self.assertEqual(sample.memory_limit, 9900)
                            self.assertEqual(sample.available, 2050)

    def test_unrestricted_hierarchy_root_can_lack_both_controllers(self):
        for key in ('cpu.max','memory.max','memory.high'):
            (self.parent/key).unlink()
        self.assertIsNone(self.sample.read(0))
        self.assertEqual(self.sample.read(3), (0., 2150))

    def test_leaf_budget_keeps_a_tighter_parent_quota_when_counters_lag(self):
        write(self.parent, cpu_max='50000 100000')
        self.assertIsNone(self.sample.read(0))
        write(self.leaf, cpu_stat='usage_usec 1502000')
        self.assertEqual(self.sample.read(3), (1., 2150))

    def test_fractional_quota_and_current_affinity(self):
        write(self.leaf, cpu_max='50000 100000')
        self.assertIsNone(self.sample.read(0))
        write(self.leaf, cpu_stat='usage_usec 752000')
        self.assertEqual(self.sample.read(3), (.5, 2150))
        self.affinity.return_value = {3}
        write(self.leaf, cpu_max='max 100000')
        self.assertIsNone(self.sample.read(4))
        write(self.leaf, cpu_stat='usage_usec 1752000')
        self.assertEqual(self.sample.read(5), (1., 2150))

    def test_high_or_oom_delta_even_on_ancestor(self):
        write(self.parent, memory_max=15000)
        self.assertIsNone(self.sample.read(1))
        for i,key in enumerate(('high','oom','oom_kill'), 2):
            scope = self.parent if key=='high' else self.leaf
            path = scope/'memory.events'
            path.write_text(path.read_text().replace(key+' 0',key+' 1'))
            self.assertEqual(self.sample.read(i), (1., 0))
        self.assertEqual(self.sample.read(5), (0., 2150))

    def test_partial_resources_do_not_hide_new_oom_events(self):
        for key in ('memory.stat', 'memory.current', 'memory.max', 'cpu.stat'):
            with self.subTest(key=key):
                sample = Sampler()
                self.assertIsNone(sample.read(0))
                self.assertEqual(sample.read(3), (0., 2150))
                path = self.leaf/key
                previous = path.read_text()
                path.unlink()
                write(self.leaf, memory_events='high 0\noom 1\noom_kill 0')
                try:
                    self.assertEqual(sample.read(6), (1., 0))
                    self.assertEqual(sample.available, 0)
                finally:
                    path.write_text(previous)
                    write(self.leaf, memory_events='high 0\noom 0\noom_kill 0')

    def test_missing_page_statistics_do_not_credit_unverified_cache(self):
        self.assertIsNone(self.sample.read(0))
        (self.leaf/'memory.stat').unlink()
        write(self.leaf, memory_max=9000)
        self.assertIsNone(self.sample.read(3))
        self.assertEqual(self.sample.available, 200)
        self.assertEqual(self.sample.memory_limit, 9000)

    def test_partial_events_keep_confirmed_pressure_and_block_growth(self):
        for scope in (self.parent, self.leaf):
            for broken in ('', 'high', 'high broken', 'high 1 0'):
                with self.subTest(scope=scope, broken=broken):
                    write(self.parent, memory_max=12000)
                    for path in (self.parent, self.leaf):
                        write(path, memory_events='high 0\noom 0\noom_kill 0')
                    sample = Sampler()
                    self.assertIsNone(sample.read(0))
                    self.assertEqual(sample.read(3), (0., 2150))
                    write(scope, memory_events=broken + '\noom 1\noom_kill 0')
                    self.assertEqual(sample.read(6), (1., 0))
                    self.assertEqual(sample.available, 0)
                    # No repeat from a stale count and no CPU credit for the gap.
                    self.assertIsNone(sample.read(9))
                    write(scope, memory_events='high 1\noom 1\noom_kill 0')
                    self.assertEqual(sample.read(12), (1., 0))
                    self.assertEqual(sample.read(15), (0., 2150))

    def test_initial_partial_sample_only_compares_previously_seen_counters(self):
        write(self.leaf, memory_events='oom_kill 3')
        self.assertIsNone(self.sample.read(0))
        write(self.leaf, memory_events='oom 2\noom_kill 4')
        self.assertEqual(self.sample.read(3), (1., 0))
        write(self.leaf, memory_events='high 7\noom 2\noom_kill 4')
        self.assertIsNone(self.sample.read(6))
        self.assertEqual(self.sample.read(9), (0., 2150))

    def test_invalid_dirty_count_discards_cache_credit_under_soft_limit(self):
        write(self.leaf, memory_high=9000)
        self.assertIsNone(self.sample.read(0))
        self.assertEqual(self.sample.read(3), (0., 1150))
        path = self.leaf/'memory.stat'
        original = path.read_text()
        path.write_text(original.replace('file_dirty 100', 'file_dirty broken'))
        for now in (6, 9):
            self.assertIsNone(self.sample.read(now))
            self.assertEqual(self.sample.memory_limit, 9000)
            self.assertEqual(self.sample.available, 200)
        path.write_text(original)
        self.assertIsNone(self.sample.read(12))
        self.assertEqual(self.sample.read(15), (0., 1150))

    def test_events_returning_in_same_domain_retain_baseline(self):
        self.assertIsNone(self.sample.read(0))
        (self.leaf/'memory.events').unlink()
        self.assertIsNone(self.sample.read(3))
        write(self.leaf, memory_events='high 0\noom 1\noom_kill 0')
        self.assertEqual(self.sample.read(6), (1., 0))
        self.assertEqual(self.sample.read(9), (0., 2150))

    def test_pressure_survives_a_quota_change_without_reusing_stale_cpu(self):
        self.assertIsNone(self.sample.read(0))
        write(self.leaf, memory_events='high 1\noom 0\noom_kill 0', cpu_max='100000 100000')
        self.assertEqual(self.sample.read(3), (1., 0))
        write(self.leaf, cpu_stat='usage_usec 1502000')
        self.assertEqual(self.sample.read(6), (.5, 2150))

    def test_unavailable_or_corrupt_values_do_not_reuse_an_old_sample(self):
        for key, bad in [('cpu.max','max 0'),('cpu.stat','usage_usec -1'),
                         ('memory.current','unknown'),('memory.stat','file 900'),
                         ('memory.events','high 0'),('memory.max','max')]:
            with self.subTest(file=key):
                sample = Sampler()
                path = self.leaf/key
                before = path.read_text()
                self.assertIsNone(sample.read(0))
                path.write_text(bad)
                self.assertIsNone(sample.read(3))
                path.write_text(before)
                self.assertIsNone(sample.read(6))
                self.assertEqual(sample.read(9), (0., 2150))

    def test_clock_counter_and_membership_discontinuities(self):
        self.assertIsNone(self.sample.read(3))
        self.assertIsNone(self.sample.read(3))
        self.assertIsNone(self.sample.read(1))
        self.assertIsNone(self.sample.read(float('nan')))
        self.assertIsNone(self.sample.read(5))
        write(self.leaf, cpu_stat='usage_usec 1')
        self.assertIsNone(self.sample.read(6))
        self.scopes.return_value = [self.leaf]
        self.assertIsNone(self.sample.read(9))
        self.assertEqual(self.sample.read(12), (0., 2150))
        self.affinity.side_effect = PermissionError
        self.assertIsNone(self.sample.read(15))

    def test_other_platform_or_missing_membership_has_no_estimate(self):
        with patch('sys.platform', 'darwin'):
            self.assertIsNone(self.sample.read(0))
            self.assertIsNone(self.sample.read(3))
            self.scopes.assert_not_called()
        self.scopes.return_value = []
        self.assertIsNone(self.sample.read(6))
        self.assertIsNone(self.sample.read(9))


class ScopeDiscovery(unittest.TestCase):
    def test_only_static_worker_count_falls_back_to_root_without_v2_membership(self):
        from frontier import effective_workers
        rows = {'/sys/fs/cgroup/cpu.max':'250000 100000'}
        def read(path):
            if path.as_posix() not in rows:raise FileNotFoundError
            return rows[path.as_posix()]
        with patch('sys.platform','linux'),patch.object(Path,'read_text',read), \
                patch('os.sched_getaffinity',create=True,return_value={0,1,2}):
            self.assertEqual(effective_workers(), 2)
            self.assertIsNone(Sampler().read(0))
            rows['/proc/self/cgroup']='0::/../job'
            self.assertEqual(effective_workers(), 1)

    def test_unknown_and_escaping_membership(self):
        for row in ('0::relative', '0::/../job'):
            with patch.object(Path, 'read_text', return_value=row), self.assertRaises(ValueError):
                cgroup_scopes()
        with patch.object(Path, 'read_text', return_value='1:cpu:/job'):
            self.assertFalse(cgroup_scopes())
        with patch.object(Path, 'read_text', side_effect=FileNotFoundError):
            self.assertFalse(cgroup_scopes())
