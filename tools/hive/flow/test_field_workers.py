"""Local field width is pinned to the declaration, including across restarts."""
import json
import os
import select
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase, skipUnless
from unittest.mock import patch

from cli import main
import matrix
import field_suite
from field_suite import commands, node_result
from graph import LIMIT, Halt, Spec
from station import Registry, Plan, build


class FieldWorkers(TestCase):
    def test_offline_receipt_modules_have_one_local_case_and_no_proposal(self):
        from proposal_scopes import SCOPES
        for topic, key in (('M1-REMOUNT', 'project_sdk'), ('M1-SAVE', 'linux_save_revocation'),
                           ('M2-BOOT', 'preview_startup_state'), ('M1-SCROLL', 'web_nested_scroll'),
                           ('M1-SCROLL', 'x11_nested_scroll'), ('M1-REMOUNT', 'uikit_remount_sources'),
                           ('M1-CANVAS', 'project_calendar'), ('M3-STORAGE', 'project_storage'),
                           ('M1-REMOUNT', 'uikit_remount_scroll')):
            with self.subTest(case=key):
                path = f'tools/tests/test_{key}.py'
                self.assertEqual(field_suite.select([topic]).get(key), (topic, 'unittest', path))
                self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
                self.assertEqual([k for k, row in field_suite.CASES.items() if row[2] == path], [key])
                self.assertNotIn(key, field_suite.LINUX)
                self.assertNotIn(key, field_suite.coverage_cases.FILES)
                self.assertNotIn(key, matrix.FIELD_CASES)
                self.assertNotIn(key, {case for case, _, _ in SCOPES})

    def test_install_recovery_requires_linux_and_its_own_receipt(self):
        key = 'install_recovery'
        path = 'tools/tests/test_install_recovery.py'
        self.assertEqual(field_suite.select(['M5-SIGN'])[key], ('M5-SIGN', 'unittest', path))
        self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
        self.assertEqual([k for k, row in field_suite.CASES.items() if row[2] == path], [key])
        self.assertIn(key, field_suite.LINUX)
        self.assertNotIn(key, field_suite.coverage_cases.FILES)

    def test_book_removal_is_a_separate_current_selection_case(self):
        topic, key, path = 'M1-SELECTION', 'books_removal', 'tools/tests/test_books_removal.py'
        selected = field_suite.select([topic])
        self.assertEqual(selected[key], (topic, 'unittest', path))
        self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
        self.assertEqual([name for name, row in field_suite.CASES.items() if row[2] == path], [key])
        self.assertNotIn(key, field_suite.coverage_cases.FILES)
        self.assertEqual(field_suite.CASES['book_fixture'][0], 'M4-MEDIA')
        self.assertEqual({name for name, row in selected.items() if row[1] == 'script'}, {
            'ts.foundation-image-tags', 'ts.foundation-images-search',
            'ts.foundation-images-selection', 'ts.foundation-tag-feedback',
            'ts.web-image-tag-failure', 'ts.web-image-export-source',
        })

    def test_web_image_storage_runs_each_provider_check_once(self):
        from proposal_scopes import SCOPES
        for key, path in (
            ('ts.web-image-tag-failure', 'tools/tests/test_web_image_tag_failure.ts'),
            ('ts.web-image-export-source', 'tools/tests/test_web_image_export_source.ts'),
        ):
            self.assertEqual(field_suite.select(['M1-SELECTION']).get(key), ('M1-SELECTION', 'script', path))
            self.assertEqual([k for k, row in field_suite.CASES.items() if row[2] == path], [key])
            self.assertEqual(commands(key), ['node', 'tools/run-ts.mjs', path])
            self.assertNotIn(key, field_suite.coverage_cases.FILES)
            self.assertNotIn(key, {case for case, _, _ in SCOPES})

    def test_desktop_release_checks_the_current_profile_without_rewriting_the_pinned_suite(self):
        path = 'tools/tests/test_desktop_release.py'
        key = 'desktop_release'
        self.assertEqual(field_suite.coverage_cases.OWNER[key], 'M1-INSTALL')
        self.assertEqual(field_suite.coverage_cases.FILES[key], path)
        self.assertEqual(field_suite.select(['M1-PROFILE'])[key], ('M1-PROFILE', 'unittest', path))
        self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
        self.assertEqual([k for k, row in field_suite.CASES.items() if row[2] == path], [key])
        installation = field_suite.select(['M1-INSTALL'])
        self.assertIn('linux_desktop_packages', installation)
        self.assertNotIn(key, installation)

    def test_static_application_exit_is_part_of_the_release_profile(self):
        from proposals import bindings
        name = 'node.web_application'
        path = 'tools/tests/test_web_application.mjs'
        self.assertEqual(field_suite.select(['M1-PROFILE'])[name], ('M1-PROFILE', 'node', path))
        self.assertNotIn('web_application', matrix.CASES)
        self.assertEqual(commands(name), ['node', '--experimental-vm-modules', '--test', '--test-reporter=tap', path])
        self.assertIn((name, 'platforms/web/site/application.js', path),
                      [(k, source, row[2]) for k, row, source, _ in bindings(['M1-PROFILE'])])

    def test_scroll_receipts_and_clipped_pixels_share_one_regression(self):
        from proposal_scopes import SCOPES
        name = 'compositor_scroll'
        regression = 'tools/tests/test_compositor_scroll.py'
        self.assertEqual(field_suite.select(['M1-SCROLL']).get(name), ('M1-SCROLL', 'unittest', regression))
        self.assertEqual(commands(name), [sys.executable, '-B', '-m', 'unittest', regression, '-v'])
        self.assertEqual([k for k, v in field_suite.CASES.items() if v[2] == regression], [name])
        self.assertEqual([p for k, p, _ in SCOPES if k == name], ['tools/e2e/compositor_scroll.py'])

    def test_session_reopen_and_blur_archive_have_explicit_regressions(self):
        from proposal_scopes import SCOPES
        for key, owner in (('project_sessions', 'M2-SESSIONS'), ('blur_archive', 'M1-CPU-BLUR')):
            with self.subTest(case=key):
                path = f'tools/tests/test_{key}.py'
                self.assertEqual(field_suite.select([owner]).get(key), (owner, 'unittest', path))
                self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
                self.assertEqual([k for k, v in field_suite.CASES.items() if v[2] == path], [key])
        self.assertEqual([path for k, path, _ in SCOPES if k == 'project_sessions'],
                         ['tools/e2e/run-project-sessions.py'])
        self.assertNotIn('blur_archive', {k for k, _, _ in SCOPES})

    def test_preview_proposals_include_the_startup_receipts_instead_of_scale_tests(self):
        from proposal_scopes import SCOPES
        path = 'tools/tests/test_preview_startup.py'
        self.assertEqual(field_suite.select(['M2-BOOT'])['preview_startup'], ('M2-BOOT', 'unittest', path))
        self.assertEqual(commands('preview_startup'), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
        self.assertEqual([k for k, p, _ in SCOPES if p == 'tools/e2e/run-preview-startup.py'], ['preview_startup'])

    def test_startup_diagnostics_have_a_separate_field_receipt(self):
        key = 'preview_startup_diagnostics'
        path = 'tools/tests/test_preview_startup_diagnostics.py'
        self.assertEqual(field_suite.select(['M2-BOOT']).get(key), ('M2-BOOT', 'unittest', path))
        self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
        self.assertEqual([name for name, row in field_suite.CASES.items() if row[2] == path], [key])
        self.assertNotIn(key, field_suite.coverage_cases.FILES)

    def test_input_timing_adds_a_field_receipt_without_widening_startup_proposals(self):
        from proposals import bindings
        key = 'preview_input_timing'
        path = 'tools/tests/test_preview_input_timing.py'
        selected = field_suite.select(['M2-BOOT'])
        self.assertEqual(selected[key], ('M2-BOOT', 'unittest', path))
        self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
        self.assertEqual([name for name, row in field_suite.CASES.items() if row[2] == path], [key])
        self.assertNotIn(key, field_suite.coverage_cases.FILES)
        self.assertCountEqual([(name, source, row[2]) for name, row, source, _ in bindings(['M2-BOOT'])], [
            ('preview_startup', 'tools/e2e/run-preview-startup.py', 'tools/tests/test_preview_startup.py'),
            ('node.web_startup', 'platforms/web/site/start.js', 'tools/tests/test_web_startup.mjs'),
        ])

    def test_cache_rows_and_hidden_project_updates_use_their_actual_tasks(self):
        from proposal_scopes import SCOPES
        paths = {key: path for key, path, _ in SCOPES}
        for key, owner, runner in (('image_gallery', 'M1-IMAGE-CACHE', 'run-image-gallery'),
                                   ('project_sources', 'M1-REMOUNT', 'run-project-sources')):
            with self.subTest(case=key):
                path = f'tools/tests/test_{key}.py'
                self.assertEqual(field_suite.select([owner]).get(key), (owner, 'unittest', path))
                self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
                self.assertEqual(paths.get(key), f'tools/e2e/{runner}.py')
        selection = field_suite.select(['M1-SELECTION'])
        self.assertNotIn('image_gallery', selection)
        self.assertIn('ts.foundation-images-selection', selection)

    def test_registered_cpu_pixels_and_preview_scale_have_separate_owners(self):
        for topic, key in (('M1-CPU-BLUR', 'effect_pixels'), ('M2-BOOT', 'web_rendering')):
            with self.subTest(topic=topic):
                path = 'tools/tests/test_' + key + '.py'
                self.assertEqual(field_suite.select([topic])[key], (topic, 'unittest', path))
                self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])
                self.assertEqual([name for name, entry in field_suite.CASES.items() if entry[2] == path], [key])

    def test_registered_session_and_reference_checks_use_their_own_module(self):
        for topic, key in (('M2-SESSIONS', 'dev_credentials'), ('M1-SAVE', 'foundation_references')):
            path = 'tools/tests/test_' + key + '.py'
            self.assertEqual(field_suite.select([topic])[key], (topic, 'unittest', path))
            self.assertEqual(commands(key), [sys.executable, '-B', '-m', 'unittest', path, '-v'])

    def test_unittest_requires_a_complete_matching_verbose_run(self):
        path = 'tools/tests/test_sample.py'
        one = 'test_one (tools.tests.test_sample.Run.test_one) ... ok\n'
        two = 'test_two (tools.tests.test_sample.Run.test_two) ... ok\n'
        summary = '-' * 70 + '\nRan 2 tests in 0.123s\n\nOK\n'
        valid = one + two + summary
        def result(body, code=0):
            return field_suite.python_result(body, code, path)['verdict']
        self.assertEqual(result(valid), 'passed')
        self.assertEqual(result(valid.replace('\n', '\r\n')), 'passed')
        self.assertEqual(result(valid.replace('... ok', '... local diagnostic\nok') + 'flush output\n'), 'passed')
        skipped = valid.replace('... ok', "... skipped 'needs device'", 1).replace('OK', 'OK (skipped=1)')
        self.assertEqual(result(skipped), 'skipped')
        self.assertEqual(result(valid, 1), 'failed')
        for bad in (summary, one + summary, one + one + summary, valid + valid, valid + 'FAILED (errors=1)\n',
                    valid.replace('OK', 'OK (skipped=3)'), valid.replace('0.123', '...'), valid.replace('test_sample', 'test_wrong'),
                    valid.replace('... ok', '... FAIL', 1), valid.replace('... ok', '... ', 1),
                    valid.replace('... ok', '... ERROR\nok', 1), valid.replace('test_one (', 'test_other ('),
                    valid.replace('test_two', 'test_one'), valid.replace('Ran 2', 'Ran ' + '9' * 5000),
                    skipped.replace('OK (skipped=1)', 'OK'), summary + one + two):
            with self.subTest(log=bad):
                self.assertEqual(result(bad), 'failed')

    def test_catalog_checks_share_one_slot_without_serializing_unrelated_suites(self):
        def locks(key):
            return field_suite.measure_resources(Spec('one', 'measure', {'case':key}))
        self.assertTrue(locks('node_stage_a'))
        self.assertEqual(locks('docs_catalog'), locks('node_stage_a'))
        self.assertFalse(locks('node.web_startup'))

    def test_linux_remap_retry_only_covers_that_exact_cargo_skip(self):
        target = 'test_release_remaps_absolute_source_after_cargo_resolves_flags'
        path = 'tools.tests.test_linux_desktop_packages.LinuxDesktopPackageTests.'
        skip = "skipped 'Cargo path mapping probe'"
        case = f'{target} ({path}{target}) ... '
        other = f'test_other ({path}test_other) ... '
        good = f'{case}{skip}\n{other}ok\n'
        self.assertTrue(field_suite.remap_skipped(good))
        for bad in (f'{case}ok\n{other}{skip}\n', good+good, good.replace(path,'unrelated.'),
                    good.replace(skip, "skipped 'unrelated'"), '# '+good):
            with self.subTest(log=bad):
                self.assertFalse(field_suite.remap_skipped(bad))

    def test_linux_remap_recheck_binds_verdict_and_evidence(self):
        key = 'linux_desktop_packages'
        path = field_suite.CASES[key][2]
        test = f'{field_suite.REMAP_TEST} ({field_suite.REMAP_FIXTURE}) ... '
        other = 'test_other (tools.tests.test_linux_desktop_packages.LinuxDesktopPackageTests.test_other) ... ok\n'
        skip = test + "skipped 'Cargo path mapping probe'\n"
        footer = '-' * 70 + '\nRan 1 test in 0.01s\n\n'
        suite = other + skip + footer.replace('1 test ', '2 tests ') + 'OK (skipped=1)\n'
        ok = test + 'ok\n' + footer + 'OK\n'
        skipped = skip + footer + 'OK (skipped=1)\n'
        failed = test + 'FAIL\n' + footer + 'FAILED (failures=1)\n'
        cases = [(ok, 0, 'passed'), (skipped, 0, 'skipped'), (failed, 1, 'failed'),
                 (ok, 124, 'failed'), (None, 0, 'failed'), ('', 0, 'failed'),
                 (test + 'ok\n', 0, 'failed'), (other + footer + 'OK\n', 0, 'failed'),
                 (ok.replace('LinuxDesktopPackageTests', 'OtherTests'), 0, 'failed'),
                 (other + ok.replace('1 test ', '2 tests '), 0, 'failed')]
        for report, code, expected in cases:
            with self.subTest(report=report, code=code), TemporaryDirectory() as tmp:
                root = Path(tmp).resolve()
                field = SimpleNamespace(repo=root, folder=root, rev=self.sha, linux=True,
                                        files={key: field_suite.CASES[key]})
                ctx = SimpleNamespace(token='probe', revision=self.sha, alive=lambda: True,
                                      spec=Spec(key, 'linux', {'case': key}))

                def pinned(repo, revision, source, log, fixture=None):
                    self.assertEqual((repo, revision, source), (root, self.sha, path))
                    if fixture is None:
                        log.write_text(suite)
                        return 0
                    self.assertEqual(fixture, field_suite.REMAP_FIXTURE)
                    if report is not None:
                        log.write_text(report)
                    return code

                with patch('field_suite.git', return_value=self.sha), patch('delivery.I', root), \
                        patch('workshop.I', root), patch('field_suite.pinned_linux', side_effect=pinned) as run:
                    result = field_suite.Field.run_check(field, ctx, linux=True)
                    self.assertEqual(run.call_count, 2)
                    self.assertEqual(result.data['evidence'], field_suite.proof(root / f'probe-{key}.log'))
                    extra = [] if report is None else [field_suite.proof(root / 'probe-remap.log')]
                    self.assertEqual(result.data['extra'], extra)
                self.assertEqual(result.data['verdict'], expected)
                self.assertEqual((result.data['tests'], result.data['skips'], result.data['exit']),
                                 (2, int(expected == 'skipped'), code))
                roles = {'passed': [], 'skipped': ['device'], 'failed': ['outcome']}
                self.assertEqual([child.role for child in result.children], roles[expected])

    def test_sdk_build_has_its_own_budget_and_requires_a_single_completion(self):
        self.assertEqual(field_suite.case_timeout('ts.app-sdk'), 960)
        self.assertEqual(field_suite.case_timeout('docs_catalog'), 1320)
        self.assertEqual(field_suite.case_timeout('ts.command-keys'), 245)
        self.assertEqual(field_suite.case_timeout('node.sdk_build'), 245)
        marker = "APP_SDK_ARCHIVE_PASS: init, install\n"
        for text, code in [("", 0), (marker, 1), (marker, 124), (marker*2, 0), ("# "+marker, 0)]:
            with self.subTest(code=code, text=text):
                self.assertEqual(field_suite.script_result("ts.app-sdk", text, code)["verdict"], "failed")
        self.assertEqual(field_suite.script_result("ts.app-sdk", marker, 0)["verdict"], "passed")
        self.assertEqual(field_suite.script_result("ts.command-keys", "", 0)["verdict"], "passed")

    def test_signed_title_observations_are_scoped_to_the_cjk_topic(self):
        self.assertEqual(field_suite.select(['M1-CJK']), {
            'manager_title': ('M1-CJK','unittest','tools/tests/test_manager_title.py')})
        self.assertIn('tools/tests/test_manager_title.py', commands('manager_title'))

    @skipUnless(os.name == 'posix', 'requires POSIX process groups')
    def test_timeout_closes_descendant_writers_before_sealing_a_receipt(self):
        # A wrapper (npm) exits on termination, its script may still hold the log.
        # Wait for the actual grandchild to write, independent of machine load.
        script = ("import os, time\n"
                  "if os.fork() == 0: print('ready', flush=True)\n"
                  "time.sleep(12)")
        read, write = os.pipe()
        wait = subprocess.Popen.wait

        def timeout_once(process, timeout=None):
            if timeout == 42:
                self.assertTrue(select.select([read], [], [], 6)[0])
                self.assertEqual(os.read(read, 64), b'ready\n')
                raise subprocess.TimeoutExpired(process.args, timeout)
            return wait(process, timeout)

        with os.fdopen(read, 'rb') as source:
            with os.fdopen(write, 'wb') as sink, patch.object(subprocess.Popen, 'wait', timeout_once):
                self.assertEqual(matrix.run_logged([sys.executable, '-c', script], cwd=Path.cwd(),
                                                   out=sink, timeout=42), 124)
            self.assertTrue(select.select([read], [], [], 3)[0], 'a descendant still owns the log')
            self.assertEqual(source.read(1), b'')

    def test_process_group_preserves_nonzero_exit_and_combined_log(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / 'result'
            with path.open('xb') as out:
                rc = matrix.run_logged([sys.executable, '-c', 'import sys; sys.stderr.write("test"); sys.exit(3)'],
                                       cwd=tmp, out=out, timeout=15)
            self.assertEqual((rc, path.read_bytes()), (3, b'test'))

    def test_inline_text_is_only_in_the_current_field_matrix(self):
        name, key = 'inline_text', 'node.inline_text'
        path = 'tools/tests/test_inline_text.mjs'
        self.assertEqual(field_suite.select(['M1-UI-TEXT']).get(key), ('M1-UI-TEXT', 'node', path))
        self.assertEqual(commands(key), ['node', '--test', '--test-reporter=tap', path])
        self.assertEqual([k for k, row in field_suite.CASES.items() if row[2] == path], [key])
        self.assertNotIn(name, matrix.CASES)
        self.assertFalse(any(name in cases.split() for cases in matrix.NODE.values()))

    def test_mounted_access_recovery_does_not_replace_the_existing_host_suite(self):
        name = 'foundation_access_recovery'
        key, path = 'node.' + name, 'tools/tests/test_' + name + '.mjs'
        shell = field_suite.select(['M1-SHELL'])
        recovery = field_suite.select(['M1-RECOVERY'])
        self.assertEqual(shell.get(key), ('M1-SHELL', 'node', path))
        self.assertEqual(commands(key), ['node', '--test', '--test-reporter=tap', path])
        self.assertNotIn(key, recovery)
        self.assertEqual(recovery['foundation_access'][2], 'tools/tests/test_foundation_access.py')
        self.assertEqual([k for k, row in field_suite.CASES.items() if row[2] == path], [key])
        self.assertNotIn(name, matrix.CASES)

    def test_settings_scenes_are_independent_node_cases_for_m4_ux(self):
        suite = field_suite.select(['M4-UX'])
        for name in ('settings_solid', 'settings_redux'):
            key, path = 'node.' + name, 'tools/tests/test_' + name + '.mjs'
            self.assertEqual(suite[key], ('M4-UX', 'node', path))
            self.assertEqual(commands(key), ['node', '--test', '--test-reporter=tap', path])
            self.assertEqual([k for k, row in field_suite.CASES.items() if row[2] == path], [key])
            self.assertNotIn(name, matrix.CASES)  # The original pinned matrix stays frozen.

    def test_settings_require_a_single_complete_scene_report_as_well_as_tap(self):
        tap = '# tests 1\n# pass 1\n# fail 0\n# cancelled 0\n# skipped 0\n# todo 0\n'
        def report(fields):
            checks = [dict(field=k, passed=True) for k in fields.split()]
            return dict(green=True, passed=True, checks=checks)
        solid = report('endpoint environment telemetry autoRetry reset auditPagination attachment')
        redux = report('telemetry retries endpoint env')
        def line(row):
            return '# ' + json.dumps(row) + '\n'
        for name, good, wrong in [('settings_solid', solid, redux), ('settings_redux', redux, solid)]:
            checks = good['checks']
            valid = line(good) + tap
            self.assertEqual(node_result(valid, 0, name=name), dict(verdict='passed', tests=1, skips=0))
            self.assertEqual(node_result(valid, 1, name=name)['verdict'], 'failed')
            for bad in (tap, '# {\n' + tap, line(wrong) + tap, line(good) + valid, line(good),
                        line(dict(good, passed=False)) + tap, line(dict(good, checks=[])) + tap,
                        line(dict(good, checks=checks[:-1])) + tap,
                        line(dict(good, checks=checks[:-1] + checks[:1])) + tap,
                        line(dict(good, checks=checks[:-1] + [dict(checks[-1], passed=False)])) + tap):
                with self.subTest(name=name, log=bad):
                    self.assertEqual(node_result(bad, 0, name=name)['verdict'], 'failed')

    def test_node_receipts_require_tap_with_and_without_vm_modules(self):
        for case in ("web_file_drop", "web_video", "web_startup", "web_application"):
            with self.subTest(case=case):
                args = commands("node." + case)
                self.assertIn("--test-reporter=tap", args[:-1])
                self.assertEqual("--experimental-vm-modules" in args, case in ("web_startup", "web_application"))
                self.assertEqual(args[-1], "tools/tests/test_" + case + ".mjs")
        tap = "# tests 2\n# pass 2\n# fail 0\n# skipped 0\n# cancelled 0\n# todo 0\n"
        self.assertEqual(node_result(tap, 0), dict(verdict="passed", tests=2, skips=0))
        self.assertEqual(node_result(tap, 1)["verdict"], "failed")
        self.assertEqual(node_result("ℹ tests 2\nℹ pass 2\n", 0)["verdict"], "failed")

    def test_node_receipt_rejects_truncated_or_ambiguous_counters(self):
        rows = ["# tests 3", "# pass 3", "# fail 0", "# cancelled 0", "# skipped 0", "# todo 0"]
        for i in range(len(rows)):
            with self.subTest(missing=rows[i]):
                self.assertEqual(node_result("\n".join(rows[:i]+rows[i+1:]), 0)["verdict"], "failed")
        for extra in ("# fail 1", "# pass 3", "# tests 42"):
            with self.subTest(extra=extra):
                self.assertEqual(node_result("\n".join([extra, *rows]), 0)["verdict"], "failed")
        self.assertEqual(node_result("\r\n".join(rows), 0)["verdict"], "passed")

    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.registry = Registry(Path(tmp.name) / 'queue.db')
        self.sha = 'a' * 40

    def test_default_record_does_not_invalidate_existing_queues(self):
        plan = Plan('old', self.sha)
        self.assertNotIn('workers', json.loads(plan.record()))
        self.assertIsNone(plan.workers)

    def test_round_trip_limits_and_restored_worker_count(self):
        requested = Plan('suite', self.sha, topics=('M1-CI',), workers=LIMIT)
        self.registry.put(requested)
        reopened = Registry(self.registry.db).load('suite')
        self.assertEqual(reopened.workers, LIMIT)
        with patch('station.scoped'), patch('station.exclusive'), patch('station.replayable', return_value=False), \
                patch('field_suite.Field') as factory:
            build(reopened)
            self.assertEqual(factory.call_args.kwargs['workers'], LIMIT)
        with self.assertRaises(Halt):
            self.registry.put(Plan('suite', self.sha, topics=('M1-CI',)))

    def test_invalid_option_cannot_create_work(self):
        for n in (0, -1, True, 1.0, LIMIT+1, '25'):
            with self.subTest(n=n), self.assertRaises(ValueError):
                Plan('wrong', self.sha, workers=n).record()
        with self.assertRaises(ValueError):
            Plan('fixed', self.sha, mode='focus', workers=1).record()
        with patch('cli.declare') as submit, self.assertRaises(Halt):
            main(['queue', 'a', '--contrast', '--workers', '2'])
        submit.assert_not_called()

    def test_cli_trades_no_scope_for_extra_workers(self):
        with patch('cli.declare') as submit, patch('cli.Registry'), patch('cli.display'):
            main(['queue', 'suite', '--revision', self.sha, '--topic', 'M1-CI',
                  '--workers', str(LIMIT), '--linux'])
            plan = submit.call_args.args[0]
            self.assertEqual((plan.workers, plan.topics, plan.linux), (LIMIT, ['M1-CI'], True))
