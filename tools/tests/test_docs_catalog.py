import copy
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "docs_catalog", REPO_ROOT / "tools" / "docs_catalog.py"
)
docs_catalog = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(docs_catalog)


class TestDocsCatalog(unittest.TestCase):
    def _load_repo_catalog(self) -> dict:
        return json.loads((REPO_ROOT / "docs" / "product" / "catalog.json").read_text(encoding="utf-8"))

    def test_delivery_queue_prioritizes_unblocked_work_and_keeps_evidence(self):
        catalog = self._load_repo_catalog()
        template = catalog["delivery"]["tasks"][0]
        def task(key, state, priority, dependencies=()):
            return dict(template, id=key, status=state, priority=priority, dependencies=list(dependencies),
                        limits="requires an external device", evidence=["tested revision"])

        catalog["delivery"]["tasks"] = [
            task("M2-DEVICE", "已阻塞", "P0"),
            task("M2-RUN", "待验证", "P0", ["M1-INSTALL"]),
            task("M1-INSTALL", "开发中", "P1", ["M1-BUILD"]),
            task("M1-BUILD", "已验证", "P0"),
            task("M1-REPAIR", "验收失败", "P0"),
        ]
        before = copy.deepcopy(catalog["delivery"])
        queue = docs_catalog.delivery_queue(catalog)["tasks"]
        self.assertEqual([t["id"] for t in queue], ["M1-REPAIR", "M1-INSTALL", "M2-DEVICE", "M2-RUN"])
        self.assertEqual(queue[1]["waiting_for"], [])
        self.assertEqual(queue[-1]["waiting_for"], ["M1-INSTALL"])
        self.assertEqual(catalog["delivery"], before)

    def test_delivery_propagates_priority_across_shared_prerequisites_and_preserves_ties(self):
        catalog = self._load_repo_catalog()
        template = catalog["delivery"]["tasks"][0]

        def task(key, priority, *dependencies):
            return dict(template, id=key, status="待开发", priority=priority, dependencies=list(dependencies))

        catalog["delivery"]["tasks"] = [
            task("M1-ZERO", "P5"), task("M1-ALPHA", "P5"),
            task("M1-OTHER", "P1"),
            task("M1-HOST", "P3", "M1-ZERO", "M1-ALPHA"),
            task("M1-BENCH", "P2", "M1-ZERO"),
            task("M1-RELEASE", "P0", "M1-HOST"),
        ]
        before = copy.deepcopy(catalog["delivery"])
        queue = docs_catalog.delivery_queue(catalog)["tasks"]
        self.assertEqual([(t["rank"], t["id"], t["priority"], t["effective_priority"]) for t in queue], [
            (1, "M1-ZERO", "P5", "P0"), (2, "M1-ALPHA", "P5", "P0"), (3, "M1-OTHER", "P1", "P1"),
            (4, "M1-RELEASE", "P0", "P0"), (5, "M1-HOST", "P3", "P0"), (6, "M1-BENCH", "P2", "P2"),
        ])
        self.assertEqual(queue[4]["waiting_for"], ["M1-ZERO", "M1-ALPHA"])
        self.assertEqual(catalog["delivery"], before)

    def test_delivery_rejects_verified_task_with_an_unverified_prerequisite(self):
        catalog = self._load_repo_catalog()
        template = catalog["delivery"]["tasks"][0]
        for state in ("部分完成", "待验证", "验收失败", "已阻塞", "已被替代", "已废弃"):
            with self.subTest(state=state), self.assertRaisesRegex(ValueError, "M1-RUN: unverified dependency M1-BUILD"):
                catalog["delivery"]["tasks"] = [
                    dict(template, id="M1-BUILD", status=state, dependencies=[], limits="needs a build", evidence=["old"]),
                    dict(template, id="M1-RUN", status="已验证", dependencies=["M1-BUILD"], evidence=["test"]),
                ]
                docs_catalog.delivery_queue(catalog)

    def test_delivery_rejects_untraceable_work_and_false_completion(self):
        catalog = self._load_repo_catalog()
        template = catalog["delivery"]["tasks"][0]
        for change, message in [
            ({"status": "已验证", "evidence": []}, "evidence"),
            ({"status": "已阻塞", "limits": ""}, "blocker"),
            ({"feature": "FTR-XXX-000"}, "unknown feature"),
            ({"dependencies": ["M1-UNKNOWN"]}, "unknown delivery"),
            ({"dependencies": [template["id"]]}, "dependency cycle"),
            ({"priority": "P9"}, "priority"),
            ({"decisions": []}, "decisions"),
            ({"decisions": ["video", "video"]}, "duplicate delivery decision"),
            ({"decisions": ["unknown"]}, "unknown or duplicate"),
        ]:
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, message):
                catalog["delivery"]["tasks"] = [{**template, **change}]
                docs_catalog.delivery_queue(catalog)
        catalog["delivery"]["tasks"] = [template, template]
        with self.assertRaisesRegex(ValueError, "duplicate"):
            docs_catalog.delivery_queue(catalog)

    def test_decision_requires_every_host_and_scoped_evidence(self):
        catalog = self._load_repo_catalog()
        targets = catalog["delivery"]["decisions"]["video"]["targets"]
        original = copy.deepcopy(targets)
        for target in docs_catalog.DELIVERY_TARGETS:
            with self.subTest(target=target), self.assertRaisesRegex(ValueError, "one route per"):
                del targets[target]
                try:
                    docs_catalog.delivery_queue(catalog)
                finally:
                    targets[target] = copy.deepcopy(original[target])
        for key in ("path", "adapter", "remaining"):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, key):
                targets["Linux"] = {**original["Linux"], key: " "}
                docs_catalog.delivery_queue(catalog)
        targets.update(copy.deepcopy(original))
        proof = targets["Linux"]["verification"]
        for where, change, error in [
            ("Windows", {}, "different platform"),
            ("Web", {"scope": "Web Preview", "level": "production"}, "preview"),
            ("Linux", {"level": "production"}, "outstanding checks"),
            ("Linux", {"evidence": ["docs/evidence/missing-proof"]}, "missing verification"),
            ("Linux", {"evidence": ["docs/evidence/../../README.md"]}, "missing verification"),
            ("Linux", {"evidence": []}, "evidence"),
            ("Linux", {"evidence": proof["evidence"] * 2}, "duplicate verification"),
        ]:
            targets.update(copy.deepcopy(original))
            with self.subTest(where=where, error=error), self.assertRaisesRegex(ValueError, error):
                targets[where]["verification"] = {**proof, **change}
                if where == "Web":
                    targets[where]["remaining"] = ""
                docs_catalog.delivery_queue(catalog, REPO_ROOT)

    def test_product_and_six_platform_gates_do_not_inherit_linux_or_preview(self):
        catalog = self._load_repo_catalog()
        delivery = catalog["delivery"]
        gates = {t["id"]: t for t in delivery["tasks"]}
        for key in ("M7-RELEASE", "M9-FINAL", "M4-VIDEO"):
            gates[key].update(status="已验证", evidence=["test fixture"], dependencies=[])
        for decision in delivery["decisions"].values():
            route = decision["targets"]["Linux"]
            route.update(remaining="", verification=dict(scope="Linux", level="production",
                         result="test fixture", evidence=["docs/evidence/test-fixture.json"]))
        delivery["tasks"] = [gates["M7-RELEASE"]]
        self.assertEqual(docs_catalog.delivery_queue(catalog)["tasks"], [])
        delivery["tasks"] = [gates["M9-FINAL"]]
        with self.assertRaisesRegex(ValueError, "production verification missing"):
            docs_catalog.delivery_queue(catalog)
        delivery["tasks"][0]["decisions"].remove("video")
        with self.assertRaisesRegex(ValueError, "missing product decisions.*video"):
            docs_catalog.delivery_queue(catalog)
        delivery["tasks"] = [gates["M4-VIDEO"]]
        for platform, route in delivery["decisions"]["video"]["targets"].items():
            if platform == "Web":
                route.update(remaining="product", verification=dict(scope="Web Preview", level="runtime",
                             result="test fixture", evidence=["docs/evidence/test-fixture.json"]))
            else:
                route.update(remaining="more tests", verification=dict(scope=platform, level="runtime",
                             result="test fixture", evidence=["docs/evidence/test-fixture.json"]))
        with self.assertRaisesRegex(ValueError, "platform verification missing for video/Web"):
            docs_catalog.delivery_queue(catalog)
        delivery["decisions"]["video"]["targets"]["Web"]["verification"]["scope"] = "Web"
        self.assertEqual(docs_catalog.delivery_queue(catalog)["tasks"], [])

    def test_repo_catalog_and_markdown_links_are_valid_and_fresh(self):
        exit_code = docs_catalog.main(["--repo-root", str(REPO_ROOT), "--check"])
        self.assertEqual(exit_code, 0)

    def test_upstream_archives_and_project_links_are_checked(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            upstream = root / "docs/references/ui/UPSTREAM-AGENTS.md"
            upstream.parent.mkdir(parents=True)
            upstream.write_text("[example](missing.png)", encoding="utf-8")
            project = root / "docs/README.md"
            project.write_text("[upstream](references/ui/UPSTREAM-AGENTS.md)", encoding="utf-8")
            files = docs_catalog.collect_repo_markdown_files(root)
            self.assertCountEqual(files, [project, upstream])
            with self.assertRaisesRegex(ValueError, "missing.png"):
                docs_catalog.check_markdown_links(root, files)
            upstream.write_text("# Upstream", encoding="utf-8")
            docs_catalog.check_markdown_links(root, files)
            upstream.unlink()
            with self.assertRaisesRegex(ValueError, "broken link target"):
                docs_catalog.check_markdown_links(root, [project])

    def test_document_ownership_requires_existing_entry_points(self):
        cat = self._load_repo_catalog()
        paths = {
            "TASK.md": "standalone root document",
            "apps/foundation/plan.md": "module README",
            "docs/drafts/note.md": "unknown document directory",
            "docs/summary.md": "missing direct link",
            "docs/specs/duplicate.md": "missing direct link",
            "docs/product/summary.md": "missing direct link",
            "docs/product/domains/unknown.md": "doc_path",
            "docs/product/features/FTR-IFC-999.md": "spec_path",
        }
        for path, error in paths.items():
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, error):
                docs_catalog.check_document_ownership(REPO_ROOT, cat, [REPO_ROOT / path])

    def test_rejects_duplicate_feature_id(self):
        cat = self._load_repo_catalog()
        dup = copy.deepcopy(cat["features"][0])
        cat["features"].append(dup)
        with self.assertRaisesRegex(ValueError, "duplicate feature id"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_asymmetric_depends_on_and_enables(self):
        cat = self._load_repo_catalog()
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-FRM-001"]["relations"]["depends_on"].append("FTR-FRM-002")
        with self.assertRaisesRegex(ValueError, "relations.enables is missing"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_active_dependency_on_a_retired_feature(self):
        cat = self._load_repo_catalog()
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-FRM-010"]["relations"]["depends_on"].append("FTR-FRM-001")
        by_id["FTR-FRM-001"]["relations"]["enables"].append("FTR-FRM-010")
        with self.assertRaisesRegex(ValueError, "depends on deprecated feature"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_dependency_cycle(self):
        cat = self._load_repo_catalog()
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-FRM-001"]["relations"]["depends_on"].append("FTR-FRM-002")
        by_id["FTR-FRM-002"]["relations"]["enables"].append("FTR-FRM-001")
        by_id["FTR-FRM-002"]["relations"]["depends_on"].append("FTR-FRM-001")
        by_id["FTR-FRM-001"]["relations"]["enables"].append("FTR-FRM-002")
        with self.assertRaisesRegex(ValueError, "dependency cycle"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_missing_verified_by_path(self):
        cat = self._load_repo_catalog()
        cat["features"][0]["verified_by"].append("tools/does_not_exist.py")
        with self.assertRaisesRegex(ValueError, "missing verified_by target"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_implemented_with_only_planned_component(self):
        cat = self._load_repo_catalog()
        for cmp_obj in cat["components"]:
            if cmp_obj["id"] == "CMP-HOST-RENDERER":
                cmp_obj["status"] = "planned"
                cmp_obj["kind"] = "planned"
                cmp_obj["source_paths"] = []
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-SCN-002"]["implemented_by"] = ["CMP-HOST-RENDERER"]
        by_id["FTR-SCN-002"]["status"]["development"] = "implemented"
        with self.assertRaisesRegex(ValueError, "existing component"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_retired_engine_name_on_existing_component(self):
        cat = self._load_repo_catalog()
        for cmp_obj in cat["components"]:
            if cmp_obj["id"] == "CMP-PLATFORM-WEB":
                cmp_obj["name"] = "Web/WASM Hermes & rune_web Runner"
        with self.assertRaisesRegex(ValueError, "retired engine"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_retired_engine_artifact_in_existing_summary(self):
        cat = self._load_repo_catalog()
        for cmp_obj in cat["components"]:
            if cmp_obj["id"] == "CMP-PLATFORM-WEB":
                cmp_obj["summary"] = "Cavetto Web Preview: dedicated HBC v99 worker."
        with self.assertRaisesRegex(ValueError, "retired engine"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_retired_engine_name_on_accepted_feature_summary(self):
        cat = self._load_repo_catalog()
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-DEV-001"]["summary"] += " Recreates a fresh Hermes VM on reload."
        with self.assertRaisesRegex(ValueError, "retired engine"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_retired_engine_name_on_accepted_feature_platforms(self):
        cat = self._load_repo_catalog()
        by_id = {f["id"]: f for f in cat["features"]}
        by_id["FTR-DEV-008"]["platforms"] = "First-party app adapter for Hermes-hosted frameworks."
        with self.assertRaisesRegex(ValueError, "retired engine"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_retired_engine_name_on_accepted_contract_summary(self):
        cat = self._load_repo_catalog()
        for ctr in cat["contracts"]:
            if ctr["id"] == "CTR-HOST-CONTRACT-0.1":
                ctr["summary"] = "Frozen boundary for the Full Hermes VM."
        with self.assertRaisesRegex(ValueError, "retired engine"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_allows_retired_engine_in_deprecated_records_and_evidence(self):
        cat = self._load_repo_catalog()
        by_id = {f["id"]: f for f in cat["features"]}
        self.assertEqual(by_id["FTR-FRM-001"]["status"]["decision"], "deprecated")
        self.assertIn("Hermes", by_id["FTR-FRM-001"]["title"])
        by_id["FTR-DEV-005"]["evidence"].append("历史（Hermes，已退役）：cargo test --features scope-debug -p cavetto-hermes-bridge")
        docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_verified_without_evidence(self):
        cat = self._load_repo_catalog()
        verified_ftr = next(f for f in cat["features"] if f["status"]["verification"] == "verified")
        verified_ftr["evidence"] = []
        with self.assertRaisesRegex(ValueError, "non-empty verified_by and evidence"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_stale_generated_markdown(self):
        with tempfile.TemporaryDirectory() as tmp:
            stale = Path(tmp) / "feature-catalog.md"
            stale.write_text("# stale\n", encoding="utf-8")
            with self.assertRaises(SystemExit):
                docs_catalog.main(
                    [
                        "--repo-root",
                        str(REPO_ROOT),
                        "--output",
                        str(stale),
                        "--check",
                    ]
                )

    def test_rejects_unknown_contract_owner(self):
        cat = self._load_repo_catalog()
        cat["contracts"][0]["owner_domain"] = "DOM-ZZZ"
        with self.assertRaisesRegex(ValueError, "unknown owner_domain"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_missing_or_self_contract_dependency(self):
        for invalid in ("CTR-NONEXISTENT", self._load_repo_catalog()["contracts"][0]["id"]):
            with self.subTest(invalid=invalid):
                cat = self._load_repo_catalog()
                cat["contracts"][0]["depends_on"] = [invalid]
                with self.assertRaisesRegex(ValueError, "invalid contract dependency"):
                    docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_duplicate_contract_dependencies(self):
        cat = self._load_repo_catalog()
        cat["contracts"][0]["depends_on"] = [cat["contracts"][1]["id"]] * 2
        with self.assertRaisesRegex(ValueError, "duplicate contract dependencies"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_rejects_active_dependency_on_draft(self):
        cat = self._load_repo_catalog()
        draft = next(c for c in cat["contracts"] if c["status"] == "draft")
        cat["contracts"][0]["depends_on"] = [draft["id"]]
        with self.assertRaisesRegex(ValueError, "active contract depends on draft"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_context_resolves_ssh_workflow(self):
        cat = self._load_repo_catalog()
        ctx = docs_catalog.query_context(cat, "FTR-IFC-005")
        self.assertEqual(ctx["owner"]["id"], "DOM-IFC")
        self.assertIn(".github/workflows/ssh-debug.yml", ctx["tests"])
        self.assertNotIn("FTR-SCN-006", str(ctx))

    def test_impact_returns_direct_edges_not_transitive_closure(self):
        cat = self._load_repo_catalog()
        impact = docs_catalog.query_impact(cat, "CTR-SPIDERMONKEY-RUNTIME")
        ids = {c["id"] for c in impact["direct_contract_consumers"]}
        self.assertIn("CTR-LIVE-DEV-0.1", ids)
        self.assertNotIn("CTR-APP-UPDATE-0.1", ids)
        self.assertNotIn("CTR-UIK-ARCH-0.1", ids)
        self.assertEqual({f["id"] for f in impact["direct_feature_consumers"]}, {
            f["id"] for f in cat["features"] if "CTR-SPIDERMONKEY-RUNTIME" in f["contracts"]
        })

    def test_unknown_context_id_fails(self):
        with self.assertRaisesRegex(ValueError, "unknown catalog entity"):
            docs_catalog.query_context(self._load_repo_catalog(), "CTR-UNKNOWN")

    def test_domain_and_component_context(self):
        cat = self._load_repo_catalog()
        ctx = docs_catalog.query_context(cat, "DOM-SCN")
        self.assertTrue(ctx["owned_contracts"])
        self.assertTrue(all(c["owner_domain"] == "DOM-SCN" for c in ctx["owned_contracts"]))
        comp = docs_catalog.query_context(cat, "CMP-CI-TOOLS")
        self.assertTrue(any(f["id"] == "FTR-IFC-005" for f in comp["features"]))

    def test_rejects_broken_markdown_link(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            bad_md = tmp_root / "README.md"
            bad_md.write_text("See [broken](docs/missing-file.md).\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "broken link target"):
                docs_catalog.check_markdown_links(tmp_root, [bad_md])

    def test_markdown_links_distinguish_external_urls_and_literal_examples(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "some file.md").write_text("# Example", encoding="utf-8")
            (root / "file.md").write_text("# Example", encoding="utf-8")
            doc = root / "README.md"
            doc.write_text(
                "`[example](missing.md)` and [`symbol`](file.md).\n"
                "[`[util.inspect.custom](depth, opts, inspect)`][util.inspect.custom]\n"
                '[local](<some file.md> "title") [query](file.md?plain=1)\n'
                '[external](<https://example.org/a_(b)>) [ftp](ftp://example.org/file)\n'
                "[settings](zed://settings/agent.skills)\n",
                encoding="utf-8",
            )
            docs_catalog.check_markdown_links(root, [doc])
            doc.write_text("[`symbol`](missing.md)", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "broken link target"):
                docs_catalog.check_markdown_links(root, [doc])

    def _copy_arch_fixture(self, tmp_root: Path) -> dict:
        import shutil

        for rel in ("Cargo.toml", "docs/architecture-policy.json", "docs/ARCHITECTURE_MAP.zh-CN.md"):
            dst = tmp_root / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(REPO_ROOT / rel, dst)
        (tmp_root / "tools").mkdir()
        for pat in (
            "crates/*/Cargo.toml", "apps/*/Cargo.toml",
            "apps/*/package.json", "packages/*/package.json",
            "renderers/package.json", "shared/package.json",
        ):
            for src in REPO_ROOT.glob(pat):
                dst = tmp_root / src.relative_to(REPO_ROOT)
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, dst)
        for root_name in ("apps", "packages", "renderers", "shared"):
            for src in (REPO_ROOT / root_name).rglob("*"):
                if src.is_file() and src.name != "package.json" and src.suffix in (
                    ".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs"
                ):
                    dst = tmp_root / src.relative_to(REPO_ROOT)
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(src, dst)
        return self._load_repo_catalog()

    def test_arch_policy_rejects_disallowed_layer_dependency(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-platform-core" / "Cargo.toml"
            self._insert_dep(manifest, 'cavetto-core = { path = "../cavetto-core" }')
            with self.assertRaisesRegex(ValueError, "architecture dependency violation"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_forbidden_external_dependency(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "apps" / "foundation" / "Cargo.toml"
            self._insert_dep(manifest, 'rune = "0.1"')
            with self.assertRaisesRegex(ValueError, "architecture external dependency violation"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_unregistered_rust_rune_app_ui(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            policy_path = tmp_root / "docs" / "architecture-policy.json"
            policy = json.loads(policy_path.read_text(encoding="utf-8"))
            policy["retiring_ui"] = []
            for layer_cfg in policy["layers"].values():
                layer_cfg["forbidden_external_deps"] = [
                    dep for dep in layer_cfg["forbidden_external_deps"] if dep != "rune*"
                ]
            policy_path.write_text(json.dumps(policy, ensure_ascii=False, indent=2), encoding="utf-8")
            manifest = tmp_root / "apps" / "foundation" / "Cargo.toml"
            self._insert_dep(manifest, 'rune = "0.1"')
            with self.assertRaisesRegex(ValueError, "new Rust/Rune application UI is prohibited by I5"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_stale_retiring_ui_entry(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            policy_path = tmp_root / "docs" / "architecture-policy.json"
            policy = json.loads(policy_path.read_text(encoding="utf-8"))
            policy["retiring_ui"].append({
                "unit": "cavetto-removed-desktop",
                "component": "CMP-FOUNDATION",
                "reason": "negative-test fixture",
                "exit_criteria": "remove fixture entry",
            })
            policy_path.write_text(json.dumps(policy, ensure_ascii=False, indent=2), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "stale retiring_ui entries"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_missing_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-install" / "Cargo.toml"
            text = manifest.read_text(encoding="utf-8").replace("[package.metadata.cavetto]", "[package.metadata.other]")
            manifest.write_text(text, encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"missing \[package\.metadata\.cavetto\]"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_stale_exception(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            policy_path = tmp_root / "docs" / "architecture-policy.json"
            policy = json.loads(policy_path.read_text(encoding="utf-8"))
            self._add_policy_fixture_violation(tmp_root, policy, add_dep=False)
            policy_path.write_text(json.dumps(policy, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "stale known_violations"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_unlisted_zed_patch_script(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            (tmp_root / "tools" / "patch_zed_extra.py").write_text("# forbidden\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "retired UI build path"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_retired_engine_even_under_an_alias(self):
        for dep in ('ui = { package = "gpui_platform", version = "0.1" }',
                    'ui = { path = "../../.zed-source/crates/ui" }',
                    'ui = { git = "https://github.com/zed-industries/zed.git" }'):
            with self.subTest(dep=dep), tempfile.TemporaryDirectory() as tmp:
                tmp_root = Path(tmp)
                cat = self._copy_arch_fixture(tmp_root)
                manifest = tmp_root / "crates" / "cavetto-rune-host-renderer" / "Cargo.toml"
                self._insert_dep(manifest, dep)
                with self.assertRaisesRegex(ValueError, "retired UI dependency"):
                    docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_stale_architecture_map(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            arch_map = tmp_root / "docs" / "ARCHITECTURE_MAP.zh-CN.md"
            arch_map.write_text(
                f"{docs_catalog.ARCH_BEGIN_MARKER}\n# stale\n{docs_catalog.ARCH_END_MARKER}\n",
                encoding="utf-8",
            )
            arch = docs_catalog.validate_architecture_policy(tmp_root, cat)
            expected = docs_catalog.replace_generated_arch_block(
                arch_map.read_text(encoding="utf-8"),
                docs_catalog.render_architecture_model_block(arch),
            )
            self.assertNotEqual(arch_map.read_text(encoding="utf-8"), expected)

    # ------------------------------------------------------------------
    # G01-G08 negative samples: each mechanical rule must reject a sample
    # and point at the offending unit/file.
    # ------------------------------------------------------------------

    def _insert_dep(self, manifest: Path, line: str) -> None:
        text = manifest.read_text(encoding="utf-8")
        marker = "[dependencies]\n"
        self.assertIn(marker, text)
        manifest.write_text(text.replace(marker, marker + line + "\n", 1), encoding="utf-8")

    def test_arch_policy_rejects_unscanned_cargo_manifest(self):
        import shutil
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            stray = tmp_root / "platforms" / "stray" / "Cargo.toml"
            # platforms/ is not exempt from Cargo manifest scanning
            stray.parent.mkdir(parents=True, exist_ok=True)
            stray.write_text('[package]\nname = "stray"\nversion = "0.1.0"\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"unscanned Cargo manifest\(s\): \['platforms/stray/Cargo.toml'\]"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_workspace_member_without_unit_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            root = tmp_root / "Cargo.toml"
            text = root.read_text(encoding="utf-8")
            root.write_text(text.replace('"crates/cavetto-core",', '"crates/cavetto-core",\n    "crates/cavetto-new-thing",', 1), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "workspace member 'crates/cavetto-new-thing' is not covered"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_owner_domain_mismatch_with_catalog(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-install" / "Cargo.toml"
            manifest.write_text(manifest.read_text(encoding="utf-8").replace('owner_domain = "DOM-ECO"', 'owner_domain = "DOM-FRM"', 1), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "does not match catalog component CMP-CAVETTO-INSTALL owner_domain"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_component_not_covering_unit(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-install" / "Cargo.toml"
            manifest.write_text(manifest.read_text(encoding="utf-8").replace('component = "CMP-CAVETTO-INSTALL"', 'component = "CMP-CAVETTO-CORE"', 1), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "source_paths does not include the manifest"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_resolves_renamed_dependency_alias(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-core" / "Cargo.toml"
            self._insert_dep(manifest, 'badvm = { package = "cavetto-spidermonkey", path = "../cavetto-spidermonkey" }')
            with self.assertRaisesRegex(ValueError, r"architecture dependency violation: cavetto-core \(L3-core\) -> cavetto-spidermonkey \(L4-adapter\) \[normal"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_checks_target_cfg_specific_dependency(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-core" / "Cargo.toml"
            manifest.write_text(
                manifest.read_text(encoding="utf-8")
                + '\n[target.\'cfg(target_os = "android")\'.dependencies]\n'
                + 'cavetto-rune-host-renderer = { path = "../cavetto-rune-host-renderer" }\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, r"android-aarch64/default.*cavetto-core/Cargo.toml"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_resolves_workspace_inherited_dependency(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "apps" / "foundation" / "Cargo.toml"
            self._insert_dep(manifest, "rune = { workspace = true }")
            with self.assertRaisesRegex(ValueError, r"architecture external dependency violation: cavetto-foundation .* -> rune"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_workspace_dependency_without_root_entry(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "apps" / "foundation" / "Cargo.toml"
            self._insert_dep(manifest, "undeclared_ui = { workspace = true }")
            with self.assertRaisesRegex(ValueError, "workspace=true but \\[workspace.dependencies\\] has no entry"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_optional_dependency_enabled_only_in_all_features(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-core" / "Cargo.toml"
            self._insert_dep(manifest, 'rune = { version = "0.1", optional = true }')
            manifest.write_text(
                manifest.read_text(encoding="utf-8") + '\n[features]\nleak = ["dep:rune"]\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, r"external dependency violation: cavetto-core .*?rune \[normal \[linux-x86_64/all\]\]"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_build_dependency_layer_violation(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-core" / "Cargo.toml"
            manifest.write_text(
                manifest.read_text(encoding="utf-8")
                + '\n[build-dependencies]\ncavetto-rune-host-renderer = { path = "../cavetto-rune-host-renderer" }\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, r"cavetto-core \(L3-core\) -> cavetto-rune-host-renderer \(L4-adapter\) \[build"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_production_closure_reaching_devtools(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            policy_path = tmp_root / "docs" / "architecture-policy.json"
            policy = json.loads(policy_path.read_text(encoding="utf-8"))
            policy["layers"]["L6-prod-composition"]["allowed_internal_layers"].append("L5-devtools")
            policy_path.write_text(json.dumps(policy, ensure_ascii=False, indent=2), encoding="utf-8")
            manifest = tmp_root / "crates" / "cavetto-foundation-host" / "Cargo.toml"
            self._insert_dep(manifest, 'cavetto-dev-mcp = { path = "../cavetto-dev-mcp" }')
            with self.assertRaisesRegex(ValueError, r"production assembly closure violation: cavetto-foundation-host \(L6-prod-composition\) reaches L5 devtools cavetto-dev-mcp via cavetto-foundation-host -> cavetto-dev-mcp \[linux-x86_64\]"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_rune_wildcard_external_dependency(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            manifest = tmp_root / "crates" / "cavetto-core" / "Cargo.toml"
            self._insert_dep(manifest, 'rune_wgpu = "0.1"')
            with self.assertRaisesRegex(ValueError, r"cavetto-core \(L3-core\) -> rune_wgpu \[normal"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def _add_policy_fixture_violation(self, tmp_root: Path, policy: dict, target: str = "rune", violation_id: str = "EX-TEST", add_dep: bool = True) -> None:
        if add_dep:
            manifest = tmp_root / "apps" / "foundation" / "Cargo.toml"
            self._insert_dep(manifest, f'{target} = "0.1"')
        policy["known_violations"].append({
            "id": violation_id,
            "from": "cavetto-foundation",
            "kind": "external_normal",
            "target": target,
            "invariant": "I1",
            "verdict": "violation",
            "reason": "negative-test fixture",
            "tracking_issue": "https://github.com/tims-SP/Cavetto/issues/64",
            "expires_on": "2027-06-30",
        })

    def test_arch_policy_rejects_known_violation_without_tracking_issue(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            policy_path = tmp_root / "docs" / "architecture-policy.json"
            policy = json.loads(policy_path.read_text(encoding="utf-8"))
            self._add_policy_fixture_violation(tmp_root, policy)
            del policy["known_violations"][0]["tracking_issue"]
            policy_path.write_text(json.dumps(policy, ensure_ascii=False, indent=2), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"missing required keys \['tracking_issue'\]"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_expired_known_violation(self):
        import datetime
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            policy_path = tmp_root / "docs" / "architecture-policy.json"
            policy = json.loads(policy_path.read_text(encoding="utf-8"))
            self._add_policy_fixture_violation(tmp_root, policy)
            policy["known_violations"][0]["expires_on"] = "2020-01-01"
            policy_path.write_text(json.dumps(policy, ensure_ascii=False, indent=2), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"expired known_violation \(expires_on=2020-01-01\)"):
                docs_catalog.validate_architecture_policy(tmp_root, cat, today=datetime.date(2026, 12, 16))

    def test_arch_policy_rejects_invalid_exception_invariant_and_duplicate_id(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            policy_path = tmp_root / "docs" / "architecture-policy.json"
            for mutate, regex in (
                (lambda p: p["known_violations"][0].__setitem__("invariant", "I99"), "invalid invariant refs"),
                (lambda p: p["known_violations"][1].__setitem__("id", p["known_violations"][0]["id"]), "duplicate known_violations id"),
            ):
                case_root = tmp_root / ("case-" + ("invariant" if "invariant" in regex else "duplicate"))
                case_root.mkdir(parents=True, exist_ok=True)
                cat = self._copy_arch_fixture(case_root)
                policy = json.loads((REPO_ROOT / "docs" / "architecture-policy.json").read_text(encoding="utf-8"))
                self._add_policy_fixture_violation(case_root, policy)
                if "duplicate" in regex:
                    self._add_policy_fixture_violation(case_root, policy, target="rune", add_dep=False)
                mutate(policy)
                (case_root / "docs" / "architecture-policy.json").write_text(json.dumps(policy, ensure_ascii=False, indent=2), encoding="utf-8")
                with self.subTest(regex=regex), self.assertRaisesRegex(ValueError, regex):
                    docs_catalog.validate_architecture_policy(case_root, cat)

    def test_arch_policy_requires_the_official_workspace_rune_pin(self):
        for old, new in (("rev =", "tag ="), ("anomalyco/rune", "example/fork")):
            with self.subTest(change=new), tempfile.TemporaryDirectory() as tmp:
                tmp_root = Path(tmp)
                cat = self._copy_arch_fixture(tmp_root)
                manifest = tmp_root / "Cargo.toml"
                manifest.write_text(manifest.read_text(encoding="utf-8").replace(old, new), encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "workspace Rune must pin"):
                    docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_undeclared_js_unit(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            new_unit = tmp_root / "apps" / "newapp"
            new_unit.mkdir(parents=True)
            (new_unit / "package.json").write_text('{"name": "@cavetto/app-newapp"}\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"JS/TS package.json present but not declared in js_unit_dirs: \['apps/newapp'\]"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_unscanned_js_source_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            stray = tmp_root / "scratch" / "loose.js"
            stray.parent.mkdir(parents=True)
            stray.write_text("export const x = 1;\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"unscanned JS/TS source file: scratch/loose\.js"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_web_preview_bindings_do_not_exempt_other_sources(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            catalog = self._copy_arch_fixture(root)
            pkg = root / "pkg"
            pkg.mkdir(exist_ok=True)
            for suffix in (".js", ".d.ts", "_bg.wasm.d.ts"):
                (pkg / f"cavetto_rune_web_host{suffix}").touch()
            snippet = pkg / "snippets" / "rune-web-01234567" / "inline0.js"
            snippet.parent.mkdir(parents=True)
            snippet.write_text("export const ready = true;")
            (pkg / "cavetto_rune_web_host.js").write_text(
                "import {ready} from './snippets/rune-web-01234567/inline0.js';"
            )
            docs_catalog.validate_architecture_policy(root, catalog)
            with self.assertRaisesRegex(ValueError, "unscanned JS/TS source file: pkg/snippets"):
                snippet.with_name("unrelated.js").touch()
                docs_catalog.validate_architecture_policy(root, catalog)
            snippet.with_name("unrelated.js").unlink()
            (pkg / "loose.js").touch()
            with self.assertRaisesRegex(ValueError, r"unscanned JS/TS source file: pkg/loose\.js"):
                docs_catalog.validate_architecture_policy(root, catalog)

    def test_web_publication_validates_each_generation_separately(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            catalog = self._copy_arch_fixture(root)
            for index, directory in enumerate(("pkg", ".cavetto/web-build-123abc/pkg",
                                               ".cavetto/web-build-123abc/retired",
                                               ".cavetto/web-binding-previous")):
                output = root / directory
                snippet = output / "snippets" / f"generation-{index}.js"
                snippet.parent.mkdir(parents=True, exist_ok=True)
                snippet.write_text("export {};")
                (output / "cavetto_rune_web_host.d.ts").touch()
                (output / "cavetto_rune_web_host.js").write_text(f"import './snippets/{snippet.name}';")
            docs_catalog.validate_architecture_policy(root, catalog)
            binding = root / ".cavetto/web-build-123abc/pkg/cavetto_rune_web_host.js"
            with binding.open("a") as module:
                module.write("\n/* import './snippets/generation-0.js'; */\n")
                module.write("const fake = `import './snippets/generation-0.js';`;\n")
            for stray in ("web-build-123abc/pkg/snippets/generation-0.js",
                          "web-build-123abc/pkg/extra.js", "web-binding-previous/extra.js",
                          "web-build-123abc/unrelated/cavetto_rune_web_host.js"):
                file = root / ".cavetto" / stray
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text("export {};")
                with self.assertRaisesRegex(ValueError, "unscanned JS/TS source file: .cavetto/"):
                    docs_catalog.validate_architecture_policy(root, catalog)
                file.unlink()

    def test_unreachable_wasm_bindgen_module_requires_a_pinned_imported_sibling(self):
        import hashlib
        from unittest.mock import patch
        from tools import architecture_check as arch

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sibling = Path("snippets/rune-0123456789abcdef/src/platform/web/bridge.js")
            worker = sibling.with_name("wasm_worker.js")
            (root / worker.parent).mkdir(parents=True)
            (root / sibling).write_bytes(b"export {}")
            data = b"export const foo = 1"
            (root / worker).write_bytes(data)
            digest = hashlib.sha256(data).hexdigest()
            key = "rune/src/platform/web/wasm_worker.js"
            self.assertIn(key, arch.RUNE_UNUSED_MODULES)
            revision = arch.RUNE_UNUSED_REVISION
            matches = arch.generated_module
            with patch.dict(arch.RUNE_UNUSED_MODULES, {key: digest}):
                self.assertTrue(matches(root, worker, {sibling}, revision))
                self.assertFalse(matches(root, worker, set(), revision))
                self.assertFalse(matches(root, worker, {sibling}, "0" * 40))
                self.assertFalse(matches(root, worker, {Path("snippets/rune-fedcba9876543210/bridge.js")}, revision))
                for forged in ("rune-malformed", "rune-extra-0123456789abcdef", "rune-image-0123456789abcdef"):
                    path = Path("snippets", forged, *worker.parts[2:])
                    (root / path.parent).mkdir(parents=True)
                    (root / path).write_bytes(data)
                    self.assertFalse(matches(root, path, {path.with_name("bridge.js")}, revision))
                (root / worker).write_bytes(data + b"; alert(1)")
                self.assertFalse(matches(root, worker, {sibling}, revision))

    def test_arch_policy_rejects_js_public_entry_bypass(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            target = tmp_root / "apps" / "solid" / "App.tsx"
            target.write_text(target.read_text(encoding="utf-8") + '\nimport "../../packages/ui-kit/solid/base.jsx";\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"JS public entry bypass: apps/solid/App\.tsx:\d+ imports 'solid/base\.jsx' inside packages/ui-kit"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_js_production_importing_devtools(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            target = tmp_root / "apps" / "solid" / "App.tsx"
            target.write_text(target.read_text(encoding="utf-8") + '\nimport "@cavetto/devtools-redux";\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"architecture dependency violation \(JS\): @cavetto/app-solid \(app\) -> @cavetto/devtools-redux \(L5-devtools\).*production unit imports L5 dev-only tool"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_js_package_subpath_public_entry_bypass(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            target = tmp_root / "apps" / "solid" / "App.tsx"
            target.write_text(target.read_text(encoding="utf-8") + '\nimport "@cavetto/ui-kit/solid/base.tsx";\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"JS public entry bypass: apps/solid/App\.tsx:\d+ imports 'solid/base\.tsx' inside packages/ui-kit"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_js_package_subpath_production_importing_devtools(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            target = tmp_root / "apps" / "solid" / "App.tsx"
            target.write_text(target.read_text(encoding="utf-8") + '\nimport "@cavetto/devtools-redux/index.js";\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"architecture dependency violation \(JS\): @cavetto/app-solid \(app\) -> @cavetto/devtools-redux \(L5-devtools\).*production unit imports L5 dev-only tool"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_js_forbidden_external_dependency(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            target = tmp_root / "apps" / "solid" / "App.tsx"
            target.write_text(target.read_text(encoding="utf-8") + '\nimport "rune";\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"architecture external dependency violation \(JS\): @cavetto/app-solid \(app\) -> rune"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_arch_policy_rejects_js_import_cycle(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            target = tmp_root / "shared" / "scene.js"
            target.write_text(target.read_text(encoding="utf-8") + '\nimport "../renderers/solid.js";\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"architecture dependency cycle detected: .*@cavetto/renderer-solid.*@cavetto/shared-scene"):
                docs_catalog.validate_architecture_policy(tmp_root, cat)

    def test_mermaid_check_rejects_html_tags_with_location(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            md = tmp_root / "docs" / "sample.md"
            md.parent.mkdir(parents=True)
            md.write_text("# t\n\n```mermaid\nflowchart TB\n  A[\"L1<br/>detail\"] --> B\n```\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"docs/sample\.md:5: Mermaid block contains HTML tag '<br/>'"):
                docs_catalog.check_mermaid_blocks(tmp_root, [md])

    def test_mermaid_check_rejects_html_labels_true(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            md = tmp_root / "docs" / "sample.md"
            md.parent.mkdir(parents=True)
            md.write_text("```mermaid\n%%{init: {\"flowchart\": {\"htmlLabels\": true}}}%%\nflowchart TB\n  A --> B\n```\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"docs/sample\.md:2: Mermaid block enables htmlLabels: true"):
                docs_catalog.check_mermaid_blocks(tmp_root, [md])

    def test_repo_mermaid_blocks_are_html_free(self):
        files = docs_catalog.collect_repo_markdown_files(REPO_ROOT)
        count = docs_catalog.check_mermaid_blocks(REPO_ROOT, files)
        self.assertGreaterEqual(count, 4)

    def test_repeated_code_links_recheck_the_path_and_current_source_contents(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "entry.py"
            source.write_text("def read(): pass\n", encoding="utf-8")
            doc = root / "README.md"
            doc.write_text("[a](entry.py::read) [b](entry.py#read)\n", encoding="utf-8")
            verified = set()
            docs_catalog.check_markdown_links(root, [doc], verified=verified)
            self.assertEqual(len(verified), 1)
            source.write_text("def edit(): pass\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "missing Python symbol 'read'"):
                docs_catalog.check_markdown_links(root, [doc], verified=verified)
            source.unlink()
            with self.assertRaisesRegex(ValueError, "broken link"):
                docs_catalog.check_markdown_links(root, [doc], verified=verified)

    def test_verify_code_ref_validates_symbols_and_json_pointers(self):
        docs_catalog.verify_code_ref(REPO_ROOT, "crates/cavetto-core/src/storage.rs::StorageSpaces", context="test")
        docs_catalog.verify_code_ref(REPO_ROOT, "crates/cavetto-core/src/storage.rs::StorageSpaces::unified", context="test")
        docs_catalog.verify_code_ref(REPO_ROOT, "crates/cavetto-core/src/storage.rs::UninstallLevel::RetainAppData", context="test")
        docs_catalog.verify_code_ref(REPO_ROOT, "crates/cavetto-core/src/tasks.rs::SaveReceipt::sha256", context="test")
        docs_catalog.verify_code_ref(REPO_ROOT, "crates/cavetto-core/tests/lifecycle.rs::failed_bind_or_update_preserves_the_live_generation_but_cutover_retires_it", context="test")
        docs_catalog.verify_code_ref(REPO_ROOT, "renderers/solid.ts#createComponent", context="test")
        docs_catalog.verify_code_ref(REPO_ROOT, "tools/docs_catalog.py::query_trace", context="test")
        docs_catalog.verify_code_ref(REPO_ROOT, "schemas/docs/0.1/catalog.schema.json#/$defs/concept", context="test")
        with self.assertRaises(ValueError):
            docs_catalog.verify_code_ref(REPO_ROOT, "crates/cavetto-core/src/storage.rs::StorageSpaces::no_such_method", context="test")
        with self.assertRaises(ValueError):
            docs_catalog.verify_code_ref(REPO_ROOT, "crates/cavetto-core/src/storage.rs::UninstallLevel::NoSuchVariant", context="test")
        with self.assertRaises(ValueError):
            docs_catalog.verify_code_ref(REPO_ROOT, "schemas/docs/0.1/catalog.schema.json#/$defs/missing", context="test")

    def test_query_trace_resolves_alias_feature_and_reverse_file_path(self):
        cat = self._load_repo_catalog()
        by_alias = docs_catalog.query_trace(cat, REPO_ROOT, "三空间存储")
        self.assertIn("CON-THREE-SPACE-STORAGE", [c["id"] for c in by_alias["concepts"]])
        self.assertIn("FTR-ECO-003", [f["id"] for f in by_alias["features"]])
        self.assertTrue(any("StorageSpaces::unified" in r for r in by_alias["code_refs"]))

        by_file = docs_catalog.query_trace(cat, REPO_ROOT, "crates/cavetto-core/src/storage.rs")
        self.assertIn("CON-THREE-SPACE-STORAGE", [c["id"] for c in by_file["concepts"]])
        self.assertIn("DOM-ECO", [d["id"] for d in by_file["domains"]])
        self.assertIn("CMP-CAVETTO-CORE", [c["id"] for c in by_file["components"]])
        self.assertIn("FTR-ECO-003", [f["id"] for f in by_file["features"]])

    def test_active_repo_features_have_aliases_and_code_refs(self):
        cat = self._load_repo_catalog()
        missing = [
            f["id"]
            for f in cat["features"]
            if f["status"]["decision"] != "deprecated"
            and (not f.get("aliases") or not f.get("code_refs"))
        ]
        self.assertEqual(missing, [])
        self.assertGreaterEqual(len(cat.get("concepts", [])), 30)

    def test_inline_concept_citations_rejects_uncited_mention_and_passes_repo(self):
        cat = self._load_repo_catalog()
        docs = docs_catalog.collect_repo_markdown_files(REPO_ROOT)
        checked = docs_catalog.check_inline_concept_citations(REPO_ROOT, cat, docs)
        self.assertGreaterEqual(checked, 40)

        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            spec = tmp_root / "docs" / "specs" / "sample.md"
            spec.parent.mkdir(parents=True)
            spec.write_text("# Sample\n\nUses StorageSpaces without linking it.\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"(?s)uncited core concept mentions.*CON-THREE-SPACE-STORAGE"):
                docs_catalog.check_inline_concept_citations(tmp_root, cat, [spec])

    def test_concept_coverage_gates_reject_uncovered_entities(self):
        cat = self._load_repo_catalog()
        cat["concepts"] = [c for c in cat["concepts"] if c["id"] != "CON-TEST-HOOKS-AND-ROUTES"]
        with self.assertRaisesRegex(ValueError, r"active features not covered by any concept.*FTR-TST-003"):
            docs_catalog.validate_catalog(cat, REPO_ROOT)

    def test_query_trace_expands_pr_and_commit_history(self):
        cat = self._load_repo_catalog()
        pr_trace = docs_catalog.query_trace(cat, REPO_ROOT, "PR#161")
        self.assertEqual(pr_trace["matched_entities"][0]["id"], "PR#161")
        self.assertEqual(pr_trace["history"][0]["id"], "PR#161")
        self.assertIn("CON-WASI-WORKER", {c["id"] for c in pr_trace["concepts"]})
        self.assertIn("FTR-FRM-010", {f["id"] for f in pr_trace["features"]})

        commit_trace = docs_catalog.query_trace(cat, REPO_ROOT, "fbe81e9")
        self.assertEqual(commit_trace["matched_entities"][0]["id"], "PR#161")
        self.assertEqual(commit_trace["history"][0]["id"], "PR#161")

        storage_trace = docs_catalog.query_trace(cat, REPO_ROOT, "StorageSpaces")
        self.assertTrue(storage_trace["history"])
        self.assertTrue(any(h["id"].startswith(("PR#", "COMMIT#")) for h in storage_trace["history"]))

        pr_ctx = docs_catalog.query_context(cat, "PR#161")
        self.assertEqual(pr_ctx["history_entry"]["id"], "PR#161")
        ftr_ctx = docs_catalog.query_context(cat, "FTR-FRM-010")
        self.assertIn("PR#161", {h["id"] for h in ftr_ctx["history"]})

    def test_validate_catalog_rejects_invalid_history_and_verifies_coverage(self):
        cat = self._load_repo_catalog()
        history = cat.get("history", [])
        self.assertGreaterEqual(len(history), 100)
        covered_domains = {d for h in history for d in h["domains"]}
        self.assertEqual(covered_domains, {d["id"] for d in cat["domains"]})

        bad_sha = self._load_repo_catalog()
        bad_sha["history"][0]["commit"] = "not-a-sha"
        with self.assertRaisesRegex(ValueError, r"invalid commit SHA"):
            docs_catalog.validate_catalog(bad_sha, REPO_ROOT)

        bad_feature = self._load_repo_catalog()
        bad_feature["history"][0]["features"].append("FTR-ZZZ-999")
        with self.assertRaisesRegex(ValueError, r"unknown feature 'FTR-ZZZ-999'"):
            docs_catalog.validate_catalog(bad_feature, REPO_ROOT)

    def test_query_trace_reverse_lookup_from_arbitrary_source_paths(self):
        cat = self._load_repo_catalog()
        res = docs_catalog.query_trace(cat, REPO_ROOT, "crates/cavetto-core/src/future_submodule.rs")
        self.assertIn("CMP-CAVETTO-CORE", {e["id"] for e in res["matched_entities"]})
        self.assertIn("CON-THREE-SPACE-STORAGE", {c["id"] for c in res["concepts"]})
        self.assertIn("docs/specs/runtime-and-core.md", {d for u in res["architecture_units"] for d in u["specs"]})

        js_res = docs_catalog.query_trace(cat, REPO_ROOT, "apps/foundation/feed-reader.tsx")
        self.assertEqual([u["kind"] for u in js_res["architecture_units"] if u["dir"] == "apps/foundation" and u["component"] == "CMP-FOUNDATION-APPS"], ["npm"])

    def test_code_doc_citations_rejects_missing_or_invalid_links(self):
        import shutil
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            cat = self._copy_arch_fixture(tmp_root)
            for rel_doc in ("docs/specs", "docs/product", "docs/design-system", "docs/ui-kit"):
                src_dir = REPO_ROOT / rel_doc
                if src_dir.is_dir():
                    shutil.copytree(src_dir, tmp_root / rel_doc)
            for u_dir_pat in ("crates/*/src", "apps/*/src"):
                for src_dir in REPO_ROOT.glob(u_dir_pat):
                    dst_dir = tmp_root / src_dir.relative_to(REPO_ROOT)
                    shutil.copytree(src_dir, dst_dir, dirs_exist_ok=True)
            arch = docs_catalog.validate_architecture_policy(tmp_root, cat)
            self.assertGreaterEqual(docs_catalog.check_code_doc_citations(tmp_root, cat, arch), 34)

            # Removing Spec: comment from an entry file must fail
            lib_rs = tmp_root / "crates" / "cavetto-install" / "src" / "lib.rs"
            lib_rs.write_text("// no spec header\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"entry file missing `Spec:"):
                docs_catalog.check_code_doc_citations(tmp_root, cat, arch)

            # Broken doc path or unknown concept ID in a source comment must fail
            lib_rs.write_text("//! Spec: docs/specs/missing-spec.md (CON-UNKNOWN)\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"(?s)missing doc 'docs/specs/missing-spec\.md'.*unknown catalog ID 'CON-UNKNOWN'"):
                docs_catalog.check_code_doc_citations(tmp_root, cat, arch)


if __name__ == "__main__":
    unittest.main()
