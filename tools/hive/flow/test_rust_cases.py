"""Cold Rust regressions share a compiler slot and report only exact test sets."""
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch

import field_suite
import frontier
from graph import Spec
from ledger import snapshot
from station import Plan, Registry
import rust_cases


class RustChecks(TestCase):
    def test_credentials_use_only_the_offline_gateway_cases(self):
        from proposals import bindings
        key, topic = 'rust.credentials', 'M1-SECRETS'
        path = 'crates/cavetto-capability-gateway/tests/app_gateway.rs'
        tests = [
            'historical_credential_grants_and_plaintext_cannot_reenable_an_unavailable_store',
            'staged_sessions_never_persist_credential_or_grant_files',
            'signed_launch_preserves_pending_revocation_until_exclusive_reinstall',
        ]
        self.assertEqual(field_suite.select([topic]), {key: (topic, 'rust', path)})
        self.assertFalse(bindings([topic]))
        self.assertEqual(field_suite.commands(key), [
            'cargo', 'test', '--locked', '--offline', '--jobs', '2', '--color', 'never',
            '--package', 'cavetto-capability-gateway', '--test', 'app_gateway',
            '--', '--format', 'pretty', '--test-threads=1', '--exact', *tests])
        self.assertEqual(field_suite.measure_resources(Spec(key, 'measure', {'case': key})), ('cargo:field',))
        body = ''.join(f'test {name} ... ok\n' for name in sorted(tests))
        log = ('running 3 tests\n' + body +
               'test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 10 filtered out; finished in 0.01s\n')
        self.assertEqual(rust_cases.result(key, log, 0), dict(verdict='passed', tests=3, skips=0))
        partial = log.replace(f'test {tests[2]} ... ok\n', '').replace('3 tests', '2 tests').replace('3 passed', '2 passed')
        for bad in (partial, log.replace(tests[1], tests[0]), log.replace(' ... ok', ' ... ignored', 1),
                    log.replace(tests[2], 'picker_restore_respects_os_denial_and_retires_old_selections')):
            self.assertEqual(rust_cases.result(key, bad, 0)['verdict'], 'failed')

    def test_credentials_share_the_cold_checkout_and_paired_review(self):
        topics = ['M1-SECRETS', 'M1-SPACES']
        rows = [dict(id=t, ready='ready', risk=4, unlocks=[], critical=0, downstream=1) for t in topics]
        budget = frontier.checkout_mib(['M1-SPACES'])
        self.assertEqual(frontier.checkout_mib(['M1-SECRETS']), budget)
        self.assertEqual(frontier.checkout_mib(topics), budget)
        selected = frontier.choose(rows, {}, width='auto', groups=1, available_mib=budget)
        (field, review), = frontier.pairs('e'*40, 'a'*40, selected)
        self.assertEqual(set(field_suite.select(field.topics)), {'rust.credentials', 'rust.spaces'})
        self.assertEqual(tuple(review.after), (field.name,))
        self.assertCountEqual(review.topics, topics)

    def test_loopback_suites_share_one_binary_but_no_tests_or_proposals(self):
        from field_intake import sample
        from proposals import bindings
        path = 'crates/cavetto-dev-cli/tests/registry.rs'
        lines = (Path(__file__).resolve().parents[3] / path).read_text().splitlines()
        expected = {
            'rust.registry-discovery': ('M5-DISCOVER', [
                'trusted_publish_discover_download_install_and_recover_across_service_restart',
                'discovery_never_displays_explicit_direction_overrides_or_blank_application_names']),
            'rust.registry-server': ('M5-SERVER', [
                'publish_retry_after_directory_sync_failure_recovers_one_signed_object',
                'publish_conflict_preserves_the_signed_release_across_restart']),
        }
        topics = [topic for topic, _ in expected.values()]
        cases = field_suite.select(topics)
        self.assertEqual(set(cases), set(expected))
        self.assertFalse(bindings(topics))
        self.assertEqual(frontier.checkout_mib(topics), frontier.CHECKOUT_MIB + rust_cases.TARGET_MIB)
        rows = [dict(id=topic, ready='ready', risk=3, unlocks=[], critical=0, downstream=1) for topic in topics]
        selection = frontier.choose(rows, {}, groups=1)
        (field, review), = frontier.pairs('e'*40, 'a'*40, selection)
        self.assertEqual(selection['batches'][0]['cases'], 2)
        self.assertEqual(tuple(review.after), (field.name,))
        self.assertCountEqual(review.topics, topics)
        for key, (topic, tests) in expected.items():
            self.assertEqual(cases[key], (topic, 'rust', path))
            cmd = field_suite.commands(key)
            self.assertEqual(cmd[cmd.index('--package')+1:cmd.index('--')], ['cavetto-dev-cli', '--test', 'registry'])
            self.assertEqual(cmd[cmd.index('--exact')+1:], tests)
            self.assertEqual('--nocapture' in cmd, topic == 'M5-SERVER')
            self.assertEqual(field_suite.measure_resources(Spec(key, 'measure', {'case': key})), ('cargo:field',))
            ranges = set(n for start, end in rust_cases.review_ranges(key, lines) for n in range(start+1, end+1))
            self.assertTrue(set(sample(lines, case=key)) <= ranges)
        names = [name for _, source, tests in rust_cases.SUITES.values() if source == path for name in tests]
        self.assertEqual(len(names), len(set(names)))
        self.assertNotIn('--nocapture', field_suite.commands('rust.registry-ownership'))

    def test_registry_sync_bypass_on_stderr_cannot_pass_or_enter_a_result(self):
        key = 'rust.registry-server'
        topic, path, tests = rust_cases.SUITES[key]
        warning = 'directory permissions bypassed; run as an unprivileged user'
        source = (Path(__file__).resolve().parents[3] / path).read_text()
        self.assertIn('#[cfg(unix)]\n#[test]\nfn ' + tests[0] + '(', source)
        self.assertIn(warning, source)
        body = ''.join(f'test {name} ... ok\n' for name in sorted(tests))
        log = ('running 2 tests\n' + body +
               'test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 14 filtered out; finished in 0.18s\n')
        self.assertEqual(rust_cases.result(key, log, 0), dict(verdict='passed', tests=2, skips=0))
        partial = ('running 1 test\ntest ' + tests[1] + ' ... ok\n'
                   'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 14 filtered out; finished in 0.12s\n')
        self.assertEqual(rust_cases.result(key, partial, 0)['verdict'], 'failed')
        # A permission bypass returns normally. Even a warning preceding the
        # otherwise exact libtest footer has to be read from the private log.
        diagnostic = 'private-test-diagnostic\n' + warning
        script = f'import sys\nprint({diagnostic!r}, file=sys.stderr, flush=True)\nprint({log!r})'
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            field = SimpleNamespace(files=field_suite.select([topic]), folder=root, repo=root, rev='a'*40)
            ctx = SimpleNamespace(token='sample', spec=Spec(key, 'measure', {'case': key}), alive=lambda: True)
            with patch('field_suite.git', return_value=field.rev), patch('delivery.I', root), patch('workshop.I', root), \
                    patch('field_suite.commands', return_value=[sys.executable, '-B', '-c', script]):
                result = field_suite.Field.run_check(field, ctx)
            self.assertEqual(result.data['exit'], 0)
            self.assertIn(diagnostic, (root / result.data['evidence']['path']).read_text())
            self.assertEqual(result.data['verdict'], 'failed')
            self.assertEqual([node.role for node in result.children], ['outcome'])
            self.assertNotIn('private-test-diagnostic', repr(result))
            self.assertNotIn(warning, repr(result))

    def test_catalog_publications_and_development_sessions_have_distinct_owners(self):
        registry = field_suite.select(['M5-OWNERSHIP'])
        sessions = field_suite.select(['M2-SESSIONS'])
        self.assertNotIn('rust.ownership', registry)
        self.assertEqual(sessions['rust.ownership'],
                         ('M2-SESSIONS', 'rust', 'crates/cavetto-control/src/discovery/tests.rs'))
        self.assertNotIn('rust.registry-ownership', sessions)
        self.assertEqual(registry['rust.registry-ownership'],
                         ('M5-OWNERSHIP', 'rust', 'crates/cavetto-dev-cli/tests/registry.rs'))
        cmd = field_suite.commands('rust.registry-ownership')
        self.assertEqual(cmd[cmd.index('--package')+1:cmd.index('--')],
                         ['cavetto-dev-cli', '--test', 'registry'])
        self.assertEqual(cmd[cmd.index('--exact')+1:], [
            'shutdown_preserves_byte_identical_replacements_of_both_publications',
            'shutdown_preserves_recreated_publication_and_retires_only_its_peer',
        ])

    def test_registry_bin_and_integration_prove_separate_file_lifecycles(self):
        import proposals
        key = 'rust.registry-publication'
        selected = field_suite.select(['M5-OWNERSHIP'])
        self.assertIn(key, selected)
        self.assertNotIn(key, field_suite.select(['M2-SESSIONS']))
        cmd = field_suite.commands(key)
        self.assertEqual(cmd[cmd.index('--package')+1:cmd.index('--')],
                         ['cavetto-dev-cli', '--bin', 'cavetto-dev'])
        self.assertEqual(cmd[cmd.index('--exact')+1:], [
            'registry::publication::tests::only_the_exact_unchanged_file_is_retired',
            'registry::publication::tests::the_same_file_under_a_replaced_directory_is_no_longer_ours',
            'registry::publication::tests::an_unrelated_file_in_transit_is_never_deleted_or_restored_over_a_new_lease',
        ])
        sources = {k: path for k, path, _ in proposals.SCOPES if k in selected}
        self.assertEqual(sources, {key: 'crates/cavetto-dev-cli/src/registry/server.rs'})
        self.assertEqual(selected[key][2], 'crates/cavetto-dev-cli/src/registry/publication.rs')

    def test_storage_cli_wire_and_runtime_keep_their_own_test_targets(self):
        cases = field_suite.select(['M1-SCOPE'])
        self.assertEqual(set(cases), {'rust.storage-cli', 'rust.storage-wire',
                                      'rust.storage-args', 'rust.storage-admission'})
        for key, target, tests in [
            ('rust.storage-cli', ['cavetto-dev-cli', '--bin', 'cavetto-dev'], [
                'tests::reject_unclear_storage_changes_before_rpc',
                'tests::storage_rejects_invalid_selections_before_resolving_a_target',
            ]),
            ('rust.storage-wire', ['cavetto-control', '--lib'], [
                'storage::tests::export_paths_report_the_first_error_in_selection_order',
            ]),
        ]:
            with self.subTest(case=key):
                cmd = field_suite.commands(key)
                self.assertEqual(cmd[cmd.index('--package')+1:cmd.index('--')], target)
                self.assertEqual(cmd[cmd.index('--exact')+1:], tests)
                self.assertNotIn(key, field_suite.select(['M5-OWNERSHIP', 'M2-SESSIONS']))

    def test_only_registered_names_are_run_offline_in_the_correct_target(self):
        repo = Path(__file__).resolve().parents[3]
        for key, (topic, path, tests) in rust_cases.SUITES.items():
            with self.subTest(case=key):
                self.assertEqual(field_suite.select([topic])[key], (topic, 'rust', path))
                command = field_suite.commands(key)
                self.assertEqual(command[:4], ['cargo', 'test', '--locked', '--offline'])
                self.assertEqual(command[command.index('--package')+1], Path(path).parts[1])
                if key in ('rust.registry-publication', 'rust.storage-cli'):
                    self.assertEqual(command[command.index('--bin')+1], 'cavetto-dev')
                elif '/src/' in path:
                    self.assertIn('--lib', command)
                else:
                    self.assertEqual(command[command.index('--test')+1], Path(path).stem)
                self.assertEqual(command[command.index('--exact')+1:], list(tests))
                self.assertEqual(len(tests), len(set(tests)))
                source = (repo / path).read_text()
                for name in tests:
                    self.assertIn('fn ' + name.split('::')[-1] + '(', source)
        with self.assertRaises(KeyError):
            field_suite.commands('rust.unknown')

    def test_no_empty_filtered_duplicate_ignored_or_truncated_green_receipts(self):
        key = 'rust.catalog'
        a, b = rust_cases.SUITES[key][2]
        start = 'running 2 tests\n'
        body = f'test {a} ... ok\ntest {b} ... ok\n'
        end = 'test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 7 filtered out; finished in 0.11s\n'
        good = start + body + '\n' + end
        self.assertEqual(rust_cases.result(key, good, 0), dict(verdict='passed', tests=2, skips=0))
        for value in (start+end, body+end, start+body, good+good, good.replace(a,b),
                      start+end+body, body+start+end, good+'truncated second run',
                      start+body+'unexpected output\n'+end,
                      good.replace(a,'unrelated'), good.replace('2 passed','0 passed'),
                      good.replace('2 tests','1 test'), good.replace('0 ignored','1 ignored'),
                      good.replace('... ok','... ignored'), good.replace('0 failed','1 failed')):
            with self.subTest(log=value):
                self.assertEqual(rust_cases.result(key, value, 0)['verdict'], 'failed')
        self.assertEqual(rust_cases.result(key, good, 124)['verdict'], 'failed')

    def test_unscoped_suite_also_requires_space_for_cargo(self):
        with TemporaryDirectory() as tmp:
            reg = Registry(Path(tmp) / 'queue')
            reg.put(Plan('all-cases','e'*40,base='a'*40))
            with snapshot(reg.db) as conn, patch('frontier.installed', return_value=True):
                capacity = frontier.disk_budget(conn, 0)
                self.assertEqual(capacity['reserved_mib'], rust_cases.TARGET_MIB)

    def test_review_excerpts_are_limited_to_executed_functions_and_source_lines(self):
        from field_intake import sample
        repo = Path(__file__).resolve().parents[3]
        for key, (_, path, tests) in rust_cases.SUITES.items():
            with self.subTest(key=key):
                lines = (repo / path).read_text().splitlines()
                shown = sample(lines, case=key)
                self.assertLessEqual(len(shown), 52)
                self.assertTrue(all(text == lines[n-1][:138] for n,text in shown.items()))
                for test in tests:
                    header = 'fn ' + test.split('::')[-1] + '('
                    self.assertTrue(any(header in s for s in shown.values()))
        key = 'rust.storage-args'
        name = rust_cases.SUITES[key][2][0].split('::')[-1]
        block = ['    #[test]', f'    fn {name}() {{', '        assert!(ready);', '    }']
        other = ['    #[test]', '    fn unrelated() {', '        assert!(ignored);', '    }']
        lines = other + block + other
        shown = sample(lines, case=key)
        self.assertIn(7, shown)
        self.assertTrue(set(shown) <= {5,6,7,8})
        for malformed in (other, lines + block, block[:-1] + other):
            with self.assertRaises(ValueError):
                sample(malformed, case=key)

    def test_rust_compiler_is_shared_without_blocking_the_node_build(self):
        def resources(item):
            return field_suite.measure_resources(Spec(item,'measure',{'case':item}))
        lock = resources('rust.catalog')
        self.assertTrue(lock)
        self.assertEqual(lock, resources('rust.storage-args'))
        self.assertFalse(resources('node.web_startup'))
        self.assertGreater(field_suite.case_timeout('rust.catalog'), field_suite.case_timeout('node.web_startup'))

    def test_rust_group_is_independent_and_reserves_build_space_atomically(self):
        rows = [dict(id=key, ready='ready', risk=risk, unlocks=[], critical=0, downstream=0)
                for key,risk in [('M5-CATALOG',5), ('M1-CI',4), ('M1-SCOPE',3)]]
        selection = frontier.choose(rows, {}, groups=2)
        plans = list(frontier.pairs('e'*40,'a'*40,selection))
        self.assertEqual([b['topics'] for b in selection['batches']], [['M5-CATALOG','M1-SCOPE'],['M1-CI']])
        with TemporaryDirectory() as tmp:
            reg = Registry(Path(tmp) / 'queue')
            capacity = {}
            free = frontier.MIB * (frontier.HEADROOM_MIB + frontier.CHECKOUT_MIB)
            with patch('frontier.workspace_space',return_value=free):
                result = frontier.reserve(reg,'e'*40,'a'*40,plans,capacity=capacity)
            frontier.trim(selection, capacity)
            self.assertEqual(result, [p.name for p in plans[1]])
            self.assertEqual(selection['remaining'], ['M5-CATALOG','M1-SCOPE'])
            self.assertEqual(selection['batches'][0]['topics'], ['M1-CI'])
            with patch('frontier.workspace_space',return_value=free*8):
                frontier.reserve(reg,'e'*40,'a'*40,plans[:1],capacity={})
            with snapshot(reg.db) as conn, patch('frontier.installed',return_value=True), \
                    patch('frontier.workspace_space',return_value=free):
                budget = frontier.disk_budget(conn,1,reconnect=reg.pending())
            self.assertEqual(budget['admitted'], 0)
            self.assertEqual(budget['deferred_space'], [plans[0][0].name])
