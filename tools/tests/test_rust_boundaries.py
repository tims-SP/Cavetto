"""Positive and negative fixtures for the existing architecture gate."""
import json
import tempfile
import unittest
from pathlib import Path

from tools import rust_boundary_check as boundary
from tools.tests import test_docs_catalog as fixture


class RustSourceBoundaries(unittest.TestCase):
    def check(self, source):
        return boundary.source_violations(source, "crates/generic/src/lib.rs")

    def test_renamed_private_reading_state_is_rejected(self):
        for prefix in ("pub struct BusinessState", "struct Renamed<T>",
                       "struct S<T: Fn()>", "struct S<const N: usize = {2}>",
                       "struct S<const C: bool = {1 < 2}>"):
            source = prefix + " { r#read: T, folders: T, saved: T, subscriptions: T, last_read: T }"
            with self.subTest(prefix=prefix):
                self.assertRegex(self.check(source)[0], r"lib.rs:1: Rust business-state shape")

    def test_generic_fields_and_words_split_across_structs_are_allowed(self):
        self.assertEqual(self.check('''
            pub struct Story { id: String, title: String, text: String, link: String }
            struct Io { read: AtomicU64, saved: usize }
            struct A { subscriptions: Vec<String>, folders: Vec<String> }
            struct B { read: bool, saved: bool, last_read: String }
        '''), [])

    def test_comments_and_strings_do_not_create_fields(self):
        self.assertEqual(self.check('''
            /* struct Bad { subscriptions:T, /* nested */ saved:T, read:T, last_read:T, folders:T } */
            // struct Bad { subscriptions:T, saved:T, read:T, last_read:T, folders:T }
            const S: &str = r###"struct Bad { subscriptions:T, saved:T, read:T, last_read:T, folders:T }"###;
            const T: &str = "struct Bad { subscriptions:T, saved:T, read:T, last_read:T, folders:T }";
            struct Good { text: &'static str, read: bool }
        '''), [])

    def test_private_literal_attribute_reads_are_rejected(self):
        for expression in ('node.attrs.get("data-invoice-total")',
                           'node.attrs\n.contains_key(r#"data-invoice-total"#)',
                           'node.attrs["data-invoice-total"]',
                           'flag(node, "data-invoice-total")',
                           'flag(&node, "data-invoice-total")',
                           'node.attrs.get::<str>("data-invoice-total")',
                           r'node.attrs.get("\x64ata-invoice-total")',
                           r'node.attrs.get("d\u{61}ta-invoice-total")',
                           'node.attrs.get_mut(&"data-invoice-total")',
                           'node.attrs.entry("data-invoice-total").or_insert(value)',
                           'node.attrs.get_key_value("data-invoice-total")',
                           'node.attrs.remove_entry("data-invoice-total")'):
            with self.subTest(expression=expression):
                self.assertIn("private Scene attribute", self.check(expression)[0])

    def test_registered_key_does_not_exempt_another_key_in_same_file(self):
        errors = self.check('flag(node, "data-command-input"); node.attrs.get("data-reader-session");')
        self.assertEqual(len(errors), 1)
        self.assertIn("data-reader-session", errors[0])

    def test_shared_component_contracts_are_allowed(self):
        keys = {"data-command-input", "data-drawer-drag", "data-message-scroller"}
        self.assertEqual(boundary.SHARED_SCENE_KEYS, keys)
        for key in keys:
            with self.subTest(key=key):
                self.assertEqual(self.check(f'node.attrs.get("{key}"); flag(node, "{key}");'), [])

    def test_logging_forwarding_and_unrelated_maps_are_allowed(self):
        self.assertEqual(self.check('''
            trace!("data-reader-session"); send(node.attrs.clone());
            cli.flag(opt, "data-title");
            properties.get("data-reader-session"); attrs.get("data-title"); node.attrs.get("role");
            let text = r#"flag(node, "data-reader-session")"#;
        '''), [])

    def test_cfg_and_private_module_do_not_hide_a_shape(self):
        self.assertEqual(len(self.check('''
            #[cfg(target_os = "android")]
            mod hidden { struct Whatever {
                subscriptions: A, saved: A, read: A, last_read: A, folders: A
            } }
        ''')), 1)


class RustBoundaryGate(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.fixture = fixture.TestDocsCatalog()
        self.catalog = self.fixture._copy_arch_fixture(self.root)
        self.host = self.root / "crates/cavetto-dev-host/Cargo.toml"
        # Construct a compliant fixture, not a waiver for the actual checkout:
        # the real dev-only app edge must be rejected just like normal/build.
        self.host.write_text(self.host.read_text().replace(
            'cavetto-foundation-app = { package = "cavetto-foundation", path = "../../apps/foundation" }\n', ''))

    def validate(self):
        return fixture.docs_catalog.validate_architecture_policy(self.root, self.catalog, enforce_rust_boundaries=True)

    def insert(self, text):
        self.fixture._insert_dep(self.host, text)

    def test_host_alias_without_application_dependency_remains_valid(self):
        self.validate()

    def test_dev_app_dependency_is_not_exempted(self):
        self.host.write_text(self.host.read_text().replace('[dev-dependencies]\n',
            '[dev-dependencies]\nexample = { package = "cavetto-foundation", path = "../../apps/foundation" }\n'))
        with self.assertRaisesRegex(ValueError, r"Rust application dependency violation.*dev,"):
            self.validate()

    def test_renamed_normal_app_dependency_is_rejected_even_in_l6(self):
        self.insert('innocent = { package = "cavetto-foundation", path = "../../apps/foundation" }')
        with self.assertRaisesRegex(ValueError, r"Rust application dependency violation.*cavetto-foundation"):
            self.validate()

    def test_optional_app_dependency_is_checked_in_all_features(self):
        self.insert('innocent = { package = "cavetto-foundation", path = "../../apps/foundation", optional = true }')
        with self.assertRaisesRegex(ValueError, r"Rust application dependency violation.*optional=True"):
            self.validate()

    def test_target_build_app_dependency_is_rejected(self):
        with self.host.open("a") as out:
            out.write('''\n[target.'cfg(target_os = "android")'.build-dependencies]
innocent = { package = "cavetto-foundation", path = "../../apps/foundation" }
''')
        with self.assertRaisesRegex(ValueError, r"Rust application dependency violation.*build.*android"):
            self.validate()

    def test_workspace_alias_app_dependency_is_rejected(self):
        manifest = self.root / "Cargo.toml"
        manifest.write_text(manifest.read_text().replace("[workspace.dependencies]\n",
            '[workspace.dependencies]\ninnocent = { package = "cavetto-foundation", path = "apps/foundation" }\n'))
        self.insert('innocent = { workspace = true }')
        with self.assertRaisesRegex(ValueError, r"Rust application dependency violation"):
            self.validate()

    def test_indirect_app_dependency_reports_wrapper_path(self):
        policy_path = self.root / "docs/architecture-policy.json"
        policy = json.loads(policy_path.read_text())
        policy["layers"]["L6-prod-composition"]["allowed_internal_layers"].append("app")
        policy_path.write_text(json.dumps(policy))
        wrapper = self.root / "crates/cavetto-foundation-host/Cargo.toml"
        self.fixture._insert_dep(wrapper,
            'innocent = { package = "cavetto-foundation", path = "../../apps/foundation" }')
        with self.assertRaisesRegex(ValueError, r"Rust application dependency violation.*cavetto-dev-host -> cavetto-foundation-host -> cavetto-foundation"):
            self.validate()

    def test_real_entry_scans_source_in_any_library(self):
        source = self.root / "crates/cavetto-host-files/src/lib.rs"
        source.parent.mkdir()
        source.write_text('struct Renamed { subscriptions:A, saved:A, read:A, last_read:A, folders:A }')
        with self.assertRaisesRegex(ValueError, r"cavetto-host-files/src/lib.rs:1: Rust business-state shape"):
            self.validate()

    def test_nonstandard_source_location_is_scanned(self):
        source = self.root / "crates/cavetto-host-files/custom.rs"
        source.write_text('fn get(n: Node) { n.attrs.get("data-private-reader"); }')
        with self.assertRaisesRegex(ValueError, r"cavetto-host-files/custom.rs:1: Rust private Scene"):
            self.validate()

    def test_original_layer_dependency_check_is_not_replaced(self):
        manifest = self.root / "crates/cavetto-platform-core/Cargo.toml"
        self.fixture._insert_dep(manifest, 'cavetto-core = { path = "../cavetto-core" }')
        with self.assertRaisesRegex(ValueError, "architecture dependency violation"):
            self.validate()


if __name__ == "__main__":
    unittest.main()
