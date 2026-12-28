"""Pinned local libtest targets. Never accept command fragments from the catalog."""
from pathlib import Path
import re


# Topic, reviewed source, exact libtest names. Each invocation runs one test binary.
SUITES = {
    'rust.catalog': ('M5-CATALOG', 'crates/cavetto-core/tests/signed_apps.rs', (
        'discovering_apps_does_not_create_a_profile_or_interrupt_a_writer',
        'catalog_omits_only_the_damaged_app_and_notices_a_same_version_repair',
    )),
    'rust.repair': ('M5-REPAIR', 'crates/cavetto-core/tests/signed_apps.rs', (
        'repairing_requires_the_exact_selected_bytes_and_keeps_disabled_data_and_version_pin',
        'oversized_archive_is_repairable_but_oversized_metadata_stays_quarantined',
        'missing_bytes_are_repairable_but_missing_authority_is_not',
    )),
    'rust.spaces': ('M1-SPACES', 'crates/cavetto-core/tests/storage_container.rs', (
        'storage_spaces_rejects_overlapping_roots_and_enforces_three_space_isolation',
        'tiered_uninstall_retain_delete_and_retained_purge_preserve_cavetto_home',
    )),
    'rust.storage-cli': ('M1-SCOPE', 'crates/cavetto-dev-cli/src/main.rs', (
        'tests::reject_unclear_storage_changes_before_rpc',
        'tests::storage_rejects_invalid_selections_before_resolving_a_target',
    )),
    'rust.storage-wire': ('M1-SCOPE', 'crates/cavetto-control/src/storage.rs', (
        'storage::tests::export_paths_report_the_first_error_in_selection_order',
    )),
    'rust.storage-args': ('M1-SCOPE', 'crates/cavetto-runtime/src/storage_args.rs', (
        'storage_args::tests::only_absent_options_use_defaults_and_an_empty_list_stays_empty',
    )),
    'rust.storage-admission': ('M1-SCOPE', 'crates/cavetto-runtime/src/tests/storage.rs', (
        'tests::storage::storage_selection_is_validated_before_any_host_call',
        'tests::storage::storage_mutations_preserve_admission_outcomes_and_preview_denials',
    )),
    'rust.source-lookup': ('M2-MAPS', 'crates/cavetto-runtime/src/sourcemap.rs', (
        'sourcemap::tests::nested_source_lookup_keeps_direct_order_and_filters_other_surfaces',
        'sourcemap::tests::supplied_ownership_only_resolves_mounted_instances_after_a_remount',
        'sourcemap::tests::detached_parent_cannot_link_a_live_node_to_an_unrelated_ancestor',
        'sourcemap::tests::source_query_matches_complete_path_segments_not_partial_suffixes',
        'sourcemap::tests::source_path_matching_keeps_literal_slashes_urls_case_and_parent_segments',
        'sourcemap::tests::basename_query_keeps_all_full_source_candidates',
        'sourcemap::tests::ownership_limits_cycles_ambiguous_links_and_depth_in_both_directions',
        'sourcemap::tests::does_not_invent_locations_before_or_between_mappings',
        'sourcemap::tests::rejects_invalid_references_trailing_fields_and_excessive_expansion',
        'sourcemap::tests::sourcemap_vlq_decode_and_bidirectional_lookup',
    )),
    'rust.registry-publication': ('M5-OWNERSHIP', 'crates/cavetto-dev-cli/src/registry/publication.rs', (
        'registry::publication::tests::only_the_exact_unchanged_file_is_retired',
        'registry::publication::tests::the_same_file_under_a_replaced_directory_is_no_longer_ours',
        'registry::publication::tests::an_unrelated_file_in_transit_is_never_deleted_or_restored_over_a_new_lease',
    )),
    'rust.registry-ownership': ('M5-OWNERSHIP', 'crates/cavetto-dev-cli/tests/registry.rs', (
        'shutdown_preserves_byte_identical_replacements_of_both_publications',
        'shutdown_preserves_recreated_publication_and_retires_only_its_peer',
    )),
    'rust.registry-discovery': ('M5-DISCOVER', 'crates/cavetto-dev-cli/tests/registry.rs', (
        'trusted_publish_discover_download_install_and_recover_across_service_restart',
        'discovery_never_displays_explicit_direction_overrides_or_blank_application_names',
    )),
    'rust.registry-server': ('M5-SERVER', 'crates/cavetto-dev-cli/tests/registry.rs', (
        'publish_retry_after_directory_sync_failure_recovers_one_signed_object',
        'publish_conflict_preserves_the_signed_release_across_restart',
    )),
    'rust.ownership': ('M2-SESSIONS', 'crates/cavetto-control/src/discovery/tests.rs', (
        'discovery::tests::first_publication_creates_missing_parents_before_opening_records',
        'discovery::tests::only_an_exact_private_registration_can_authorize_a_local_client',
        'discovery::tests::unrelated_or_invalid_launcher_files_survive_registration_and_pruning',
        'discovery::tests::unregistered_and_nonlocal_servers_cannot_supply_discovery_tokens',
        'discovery::tests::symlinks_and_insecure_permissions_are_rejected',
        'discovery::tests::failing_to_publish_the_launchers_record_retires_the_private_registration',
        'discovery::tests::competing_publishers_cannot_steal_a_ready_path_during_selection',
        'discovery::tests::shutdown_retires_only_original_unchanged_control_files',
        'discovery::tests::shutdown_does_not_follow_a_record_into_a_replaced_parent',
    )),
    'rust.credentials': ('M1-SECRETS', 'crates/cavetto-capability-gateway/tests/app_gateway.rs', (
        'historical_credential_grants_and_plaintext_cannot_reenable_an_unavailable_store',
        'staged_sessions_never_persist_credential_or_grant_files',
        'signed_launch_preserves_pending_revocation_until_exclusive_reinstall',
    )),
}
TOPICS = frozenset(topic for topic, _, _ in SUITES.values())
TARGET_MIB = 1536
# This Unix test can return normally without exercising the failure and retry.
# Keep libtest output in the private log so such a run never earns credit.
EARLY_RETURNS = {'rust.registry-server': 'directory permissions bypassed; run as an unprivileged user'}


def command(key):
    _, path, tests = SUITES[key]
    source = Path(path)
    if source.parts[2] == 'tests':
        target = ['--test', source.stem]
    elif source.parts[1] == 'cavetto-dev-cli':
        target = ['--bin', 'cavetto-dev']
    else:
        target = ['--lib']
    flags = ['--nocapture'] if key in EARLY_RETURNS else []
    return ['cargo', 'test', '--locked', '--offline', '--jobs', '2', '--color', 'never',
            '--package', source.parts[1], *target, '--', '--format', 'pretty',
            '--test-threads=1', *flags, '--exact', *tests]


def review_ranges(key, lines):
    """Zero-based, half-open bodies of the registered, rustfmt-style test functions."""
    for name in SUITES[key][2]:
        header = 'fn ' + name.split('::')[-1] + '('
        starts = [i for i, s in enumerate(lines) if s.lstrip().startswith(header)]
        if len(starts) != 1 or not starts[0] or lines[starts[0]-1].strip() != '#[test]':
            raise ValueError('expected a single registered test: ' + name)
        start = starts[0]
        indent = lines[start].split('fn ', 1)[0]
        for end in range(start + 1, len(lines)):
            line = lines[end].rstrip()
            if line == indent + '}':
                yield start, end
                break
            if line.startswith((indent + '#[', indent + 'fn ')):
                raise ValueError('overlapping Rust tests: ' + name)
        else:
            raise ValueError('missing end of Rust test: ' + name)


def result(key, text, exit_code):
    """A successful exit with only filtered-out, ignored or other tests is insufficient."""
    expected = SUITES[key][2]
    count = len(expected)
    lines = [line for line in text.splitlines() if line.strip()]
    headers = [line for line in lines if line.startswith('running ')]
    reports = [line for line in lines if line.startswith('test result:')]
    rows = [line for line in lines if line.startswith('test ') and not line.startswith('test result:')]
    total = (rf'test result: ok\. {count} passed; 0 failed; 0 ignored; 0 measured; '
             r'\d+ filtered out; finished in \d+(?:\.\d+)?s')
    warning = EARLY_RETURNS.get(key)
    passed = (exit_code == 0 and count > 0 and not (warning and warning in text)
              and headers == [f"running {count} test{'s' if count != 1 else ''}"]
              and len(reports) == 1 and re.fullmatch(total, reports[0])
              and lines[-(count + 2):] == [*headers, *rows, *reports]
              and sorted(rows) == sorted(f'test {name} ... ok' for name in expected))
    return dict(verdict='passed' if passed else 'failed', tests=len(rows),
                skips=sum(' ... ignored' in row for row in rows))
