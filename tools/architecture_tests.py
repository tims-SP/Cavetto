"""Fast boundary regressions, run from the trusted revision."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

import yaml

import architecture_gate as gate
from architecture_facts import added

CORE = "crates/cavetto-core/src/example.rs"
WEB = "platforms/web/site/application.js"


def delta(new, old="", anchor=None, path=CORE):
    baseline = old if anchor is None else anchor
    return {k for k, _, _ in gate.file_checks(path, old.encode(), new.encode(), baseline.encode(), gate.RULES, {})}


class Boundaries(unittest.TestCase):
    def test_business_state(self):
        self.assertIn("INFO-BUSINESS", delta("struct Library { subscriptions: Vec<String> }"))
        self.assertIn("INFO-STATE-OWNER", delta("struct Cache { data: SubscriptionMap }"))
        self.assertFalse(delta("struct Limit { max_bytes: u64 }"))

    def test_rss(self):
        self.assertIn("INFO-BUSINESS-CALL", delta("fn load() { cavetto_host_feeds::parse(input); }"))
        self.assertIn("INFO-BUSINESS", delta("fn feed_limit() {}"))
        self.assertFalse(delta('fn load() {} // "rss"'))

    def test_webdav(self):
        self.assertIn("INFO-POLICY", delta('fn call() { send("PROPFIND"); }'))
        self.assertFalse(delta("fn call(method: Method) { send(method); }"))
        self.assertFalse(delta('function user() { client("PROPFIND"); }', path="apps/foundation/user.ts"))

    def test_web_and_embedded_imports(self):
        for path in (WEB, "crates/cavetto-spidermonkey/src/bootstrap.js", "apps/foundation/books.tsx"):
            for stmt in ('import x from "@cavetto/devtools-redux";', 'import "@cavetto/test-sdk";'):
                self.assertIn("DEV-IMPORT", delta(stmt, path=path))
            tools = "../" * path.count("/") + "tools/transport.js"
            self.assertIn("REVIEW-IMPORT", delta('export {x} from "' + tools + '";', path=path))
        self.assertIn("REVIEW-DYNAMIC", delta("import(build(x))", path=WEB))
        self.assertFalse(delta('import { x } from "./cavetto-wasi.js";', path=WEB))

    def test_assembly(self):
        self.assertIn("INFO-ONE", delta("new PreviewRuntime()", path=WEB))
        self.assertIn("INFO-ONE", delta("fn duplicate() { RuneUiBackend::new(); }"))
        self.assertIn("INFO-PARALLEL", delta("class LocalSceneRenderer {}", path=WEB))
        self.assertFalse(delta("fn bind(host: Host) { host.attach(); }"))
        self.assertFalse(delta("#[cfg(test)] mod tests { fn test() { RuneUiBackend::new(); } }"))

    def test_gateway_and_shared_platforms(self):
        p = "apps/foundation/books.tsx"
        self.assertFalse(delta("fetch(url)", path=p))
        self.assertIn("INFO-SIX", delta("if(process.platform) run()", path=p))
        self.assertFalse(delta("picker.pickText()", path=p))
        self.assertIn("INFO-RESOLUTION", delta("fn add() { r.register_provider(p); }"))

    def test_require_is_not_always_a_module_edge(self):
        source = """const t = "require('not-an-import')";
        function f(require) { require('openai'); }
        obj.require('openai');
        require('real-package');"""
        self.assertEqual(gate.arch.extract_js_imports(source), [("real-package", 4)])
        self.assertFalse(delta(source, path=WEB))
        self.assertTrue(delta("require('openai')", path=WEB))

    def test_unregistered_signals_never_escalate(self):
        for code in ("FUTURE", "REVIEW-FUTURE", "BLOCK-FUTURE", "INFO-GOV", "INFO-DEV-IMPORT"):
            self.assertEqual(gate.outcome(code), "info")
        self.assertFalse(gate.BLOCK & gate.REVIEW)

    def test_same_name_and_alias_have_different_evidence(self):
        benign = delta('function runtime() {} runtime()', path=WEB)
        self.assertEqual({gate.outcome(x) for x in benign}, {"info"})
        for alias in ("runtime", "unrelated"):
            found = delta(f'import {alias} from "@cavetto/test-sdk";', path=WEB)
            self.assertIn("errors", {gate.outcome(x) for x in found})

    def test_each_blocker_has_a_passing_and_failing_witness(self):
        verified = set()

        def pair(code, legal, illegal):
            self.assertNotIn(code, legal)
            self.assertIn(code, illegal)
            verified.add(code)

        for code, package in (("ENGINE", "rquickjs"), ("AI", "openai"), ("DEV-IMPORT", "@cavetto/test-sdk")):
            pair(code, delta(f'const sample="{package}"', path=WEB),
                 delta(f'import unrelated from "{package}"', path=WEB))
        pair("DEPENDENCY", delta('[package]\nname="rss"', path="Cargo.toml"),
             delta('[dependencies]\na={package="rss",version="1"}', path="Cargo.toml"))
        pair("GOV", {x[0] for x in gate.governance_changes({CORE})},
             {x[0] for x in gate.governance_changes({gate.POLICY, CORE})})
        pair("RETIRE", {x[0] for x in gate.retirement_changes(["Home"], {})},
             {x[0] for x in gate.retirement_changes(["Home"], {"LEGACY-Home":1})})
        def edges(target):
            graph = {"units":[{"name":"A"},{"name":"B"}],
                     "policy":{"known_violations":[{"from":"A","target":"B","kind":"internal_normal"}]},
                     "scopes":[("A", target, "normal", "B")]}
            return gate.graph_facts(graph,gate.RULES)
        old = edges("linux/default")
        pair("EXCEPTION", {x[0] for x in added(old,old,old)},
             {x[0] for x in added(edges("android/default"),old,old)})
        def checks(scope="Web Preview", evidence="README.md", missing=False):
            def cat(label, path, omit):
                targets = {k:{} for k in gate.RULES["targets"]}
                targets["Web"] = {"verification":{"scope":label,"result":"ok","evidence":[path]}}
                if omit:
                    del targets["Linux"]
                return {"features":[],"delivery":{"tasks":[],"decisions":{"X":{"targets":targets}}}}
            return {x[0] for x in gate.receipts(gate.ROOT,cat("Web Preview","README.md",False),
                                                 cat(scope,evidence,missing),gate.RULES)}
        pair("EVIDENCE", checks(), checks(evidence="does-not-exist.json"))
        pair("SCOPE", checks(), checks(scope="Web"))
        pair("COVERAGE", checks(), checks(missing=True))
        self.assertEqual(verified,gate.BLOCK)

    def test_standard_network_entry(self):
        for path in ("apps/foundation/books.tsx", WEB, "packages/cavetto-sdk/src/web.ts"):
            for expr in ("fetch(url)", "globalThis.fetch(url)", "window.fetch(url)",
                         "const request=fetch; request(url)", "function fetch(x){return x} fetch(1)",
                         "import fetch from 'node-fetch'; fetch(url)", "import http from 'node:http'"):
                self.assertFalse(delta(expr, path=path), (expr,path))

    def test_names_alone_cannot_block(self):
        for snippet, path in [
            ('struct Library { subscriptions: Vec<u8> }', CORE),
            ('fn feed_limit(){ log("PROPFIND"); }', CORE),
            ('fn init() { RuneUiBackend::new(); }', CORE),
            ('class LocalSceneRenderer {}', WEB),
            ('function f(process){ return process.platform; }', "apps/foundation/a.ts"),
            ('const navigator=mock; navigator.clipboard.readText()', "apps/foundation/a.ts"),
            ('registry.register_provider(x)', WEB),
        ]:
            self.assertFalse({k for k in delta(snippet,path=path) if not k.startswith("INFO-")})

    def test_actual_boundaries(self):
        self.assertIn("REVIEW-BOUNDARY",delta("fn allow() {}", path="crates/cavetto-capability-gateway/src/network.rs"))
        self.assertIn("INFO-MODEL",delta("struct Model { subscriptions: Vec<String>, last_read: u64 }"))
        self.assertIn("DEV-IMPORT",delta('import x from "@cavetto/test-sdk"',path=WEB))
        self.assertFalse(delta('import x from "./features/tools/calculator.js"',path=WEB))

    def test_api_and_assertions(self):
        self.assertIn("REVIEW-API", delta("pub fn f(i:u32){}", "pub fn f(){}"))
        self.assertIn("REVIEW-ASSERT", delta("", "assert x", path="tools/tests/test_a.py"))
        self.assertIn("REVIEW-ASSERT", delta("", "#[test] fn t(){assert_eq!(1,1);}"))
        self.assertNotIn("REVIEW-ASSERT", delta("#[test] fn t(){assert!(true);}"))

    def test_ai_and_dependencies(self):
        self.assertIn("AI", delta('import x from "openai"', path=WEB))
        self.assertIn("DEPENDENCY", delta('[dependencies]\na={package="rquickjs",version="1"}', path="Cargo.toml"))
        self.assertIn("REVIEW-LICENSE", delta('[dependencies]\na="1"', path="Cargo.toml"))

    def test_broken_parse(self):
        with self.assertRaises(ValueError):
            delta("fn a( {oops")

    def test_legacy_behavior(self):
        p = "crates/cavetto-host-home/src/lib.rs"
        baseline = "fn lookup() -> u32 { 0 }"
        self.assertFalse(delta("// note\n" + baseline, baseline, path=p))
        self.assertIn("REVIEW-LOGIC", delta(baseline.replace("0", "1"), baseline, path=p))
        self.assertIn("REVIEW-LEGACY-Home", delta(baseline + " fn extra() {}", baseline, path=p))

    def test_historical_observations_do_not_block_unrelated_changes(self):
        p = "crates/cavetto-host-home/src/lib.rs"
        old = "fn existing() -> u32 { 0 }"
        self.assertIn("INFO-LEGACY-Home", delta(old, old, "", path=p))
        self.assertNotIn("REVIEW-LEGACY-Home", delta(old, old, "", path=p))
        self.assertIn("REVIEW-LEGACY-Home", delta(old, "", old, path=p))
        self.assertIn("REVIEW-LOGIC", delta(old.replace("0", "1"), old, "", path=p))

    def test_candidate_requires_a_matching_clean_checkout(self):
        from architecture_rules import require_clean_candidate
        from unittest.mock import Mock
        repo = Mock()
        repo.resolve.return_value = "current"
        repo.work_changes.return_value = set()
        require_clean_candidate(repo, "current")
        with self.assertRaises(ValueError):
            require_clean_candidate(repo, "other")
        repo.work_changes.return_value = {"extra.ts"}
        with self.assertRaises(ValueError):
            require_clean_candidate(repo, "current")

    def test_candidate_cannot_select_a_subset(self):
        import architecture_rules as audit
        import contextlib
        import io
        for args in ([], ["--base", "HEAD", "--rule", "01"], ["--base", "HEAD", "--list"]):
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                audit.main(["--candidate", "HEAD", *args])

    def test_ratchet(self):
        call = "cavetto_host_feeds::parse(input);"
        old = "fn a() {" + call + "}"
        self.assertFalse(delta("\n" + old, old))
        self.assertFalse(delta("", old))
        for new in (old.replace("a()", "b()"), old.replace(call, call * 2)):
            self.assertIn("INFO-BUSINESS-CALL", delta(new, old))
        self.assertIn("INFO-BUSINESS-CALL", delta(old, "", old))
        self.assertIn("INFO-BUSINESS-CALL", delta(old, old, ""))

    def test_real_profiles(self):
        def facts(platforms):
            return gate.graph_facts({"units": [{"name":"A"}, {"name":"B"}],
                "policy": {"known_violations": [{"from":"A", "target":"B", "kind":"internal_normal"}]},
                "scopes": [("A", p, "normal", "B") for p in platforms]}, gate.RULES)
        linux, android = "linux-x86_64/default", "android-aarch64/default"
        old = facts([linux])
        self.assertFalse(added(old, old, old))
        for scope in ([android], [linux, android], ["linux-x86_64/all"]):
            self.assertTrue(added(facts(scope), old, old))

    def test_combined_provider_registrations(self):
        def provider(name):
            return 'ProbeDomainProvider { platform_label: "linux", capability_id: "camera", provider_id: "' + name + '" }'
        def route(*providers):
            return "fn create(){ let backends=vec![" + ",".join(providers) + "]; }"
        a, b = provider("A"), provider("B")
        for item in (a,b):
            self.assertNotIn("REVIEW-DUPLICATE", delta(route(item)))
            self.assertIn("REVIEW-PROVIDER", delta(route(item)))
        self.assertIn("REVIEW-DUPLICATE", delta(route(a,b)))
        self.assertIn("REVIEW-DUPLICATE", delta(route(b,a)))
        self.assertNotIn("REVIEW-DUPLICATE", delta(route(a,b.replace("linux", "android"))))
        guarded = delta(route("#[cfg(unix)] " + a, "#[cfg(not(unix))] " + b))
        self.assertNotIn("REVIEW-DUPLICATE", guarded)
        self.assertIn("REVIEW-CFG", guarded)

    def test_impacts(self):
        graph, catalog = gate.model(gate.ROOT)
        area = gate.impact(graph, catalog, {"crates/cavetto-host-feeds/src/lib.rs"})
        self.assertIn("cavetto-rune-web-host", area["consumers"])
        self.assertIn("cavetto-foundation-host", area["consumers"])
        self.assertIn("FTR-ECO-002", area["features"])

    def test_promotions(self):
        def cat(status):
            return {"features": [], "delivery": {"decisions": {}, "tasks": [
                {"status": status, "id":"A", "evidence":["same"]}]}}
        self.assertIn("EVIDENCE", {row[0] for row in gate.receipts(gate.ROOT, cat("开发中"), cat("已验证"), gate.RULES)})

    def test_preview_scope(self):
        def cat(scope):
            targets = {x:{} for x in gate.RULES["targets"]}
            targets["Web"] = {"verification":{"scope":scope,"result":"ok","evidence":["README.md"]}}
            return {"features": [], "delivery":{"decisions":{"sample":{"targets":targets}}, "tasks":[]}}
        self.assertIn("SCOPE", {r[0] for r in gate.receipts(gate.ROOT, cat("Web Preview"), cat("Web"), gate.RULES)})
        missing = cat("Web")
        del missing["delivery"]["decisions"]["sample"]["targets"]["Linux"]
        self.assertIn("COVERAGE", {r[0] for r in gate.receipts(gate.ROOT, cat("Web"), missing, gate.RULES)})

    def test_trigger_coverage(self):
        path = gate.ROOT / "tools/architecture-boundary.yml.example"
        workflow = yaml.load(path.read_text(), Loader=yaml.BaseLoader)
        events = workflow["on"]
        for event in ("pull_request", "merge_group", "push"):
            self.assertIn(event, events)
            self.assertFalse({"paths", "paths-ignore"} & set(events[event] or {}))
        self.assertEqual(set(events["push"]["branches"]), {"main", "delivery/**"})
        scan = workflow["jobs"]["scan"]
        self.assertEqual(scan["env"]["CANDIDATE"], "${{ github.sha }}")
        self.assertIn('--base "$BASE" --candidate "$CANDIDATE"', str(scan["steps"]))
        final = workflow["jobs"]["architecture-boundary"]
        self.assertEqual(final["if"], "always()")
        self.assertEqual(set(final["needs"]), {"scan", "independent-review"})

    def test_retired_entry(self):
        stats = delta('pub fn import() {}', path="crates/cavetto-host-feeds/src/lib.rs")
        self.assertIn("REVIEW-LEGACY-Reader", stats)
        self.assertFalse(delta("fn decode_pixels() {}", path="crates/cavetto-host-images/src/lib.rs"))

    def test_receipt_shape(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            base = root / "Web"
            base.mkdir()
            path = base / "receipt.json"
            row = {"input":"host", "scope":"Web", "result":"passed", "candidate":"a"*40, "engine":"spidermonkey",
                   "scene":"cavetto", "backend":"rune", "executionMode":"web-wasi-worker", "frames":2}
            for kind in ("trace", "frame"):
                (base / kind).write_text(kind)
                row[kind] = {"path":kind, "sha256":hashlib.sha256(kind.encode()).hexdigest()}
            path.write_text(json.dumps(row))
            gate.verify_host_receipts(root, "a"*40, ["Web"])
            for change in ({"scope":"Web Preview"}, {"candidate":"b"*40}, {"input":"synthetic"},
                           {"frames":0}, {"engine":"other"}, {"backend":"other"}):
                path.write_text(json.dumps(row | change))
                with self.assertRaises(ValueError):
                    gate.verify_host_receipts(root, "a"*40, ["Web"])
            path.write_text(json.dumps(row))
            (base / "frame").write_bytes(b"altered")
            with self.assertRaises(ValueError):
                gate.verify_host_receipts(root, "a"*40, ["Web"])


    def test_rust_field_cfg_is_not_a_general_error_exception(self):
        valid = 'fn f(x:X) { match x { X::Y { a,b,c,d,#[cfg(feature = "extra")] e, } => { run(b); } } }'
        self.assertFalse(delta(valid))
        with self.assertRaises(ValueError):
            delta(valid.replace("run(b)", "let = ;"))
        with self.assertRaises(ValueError):
            delta(valid.replace('feature = "extra"', 'feature = '))

    def test_activated_features_are_owned_per_consumer(self):
        def graph(default=False, features=(), forwarded=()):
            return gate.graph_facts({"units":[{"name":"cavetto-host-files","features":{
                "default":["alias"], "alias":["webdav"]}},
                {"name":"consumer","edges":[dict(key="alias",target="cavetto-host-files",
                default_features=default,features=features,cfg=None,dep_kind="normal")],
                "features":{"other":forwarded}}],"policy":{"known_violations":[]},"scopes":[]},gate.RULES)
        self.assertFalse(graph())
        self.assertFalse(graph(features=["local"]))
        for new in (graph(True), graph(features=["webdav"]), graph(forwarded=["alias?/webdav"])):
            self.assertTrue(added(new, graph(), graph()))
            self.assertFalse(added(new, new, new))
            self.assertTrue(added(new, graph(), new))

    def test_provider_snapshot_order_scope_and_authority(self):
        from architecture_rules import registrations
        a = dict(platform="Linux",profile="prod",assembly="main",domain="media",
                 capability="video",provider="A",policy="authoritative_source",primary="A")
        b = dict(a,provider="B",primary="B")
        def check(*items):
            return registrations(dict(stage="before-insert",revision="rev",active=list(items)), "rev")
        self.assertFalse(check(a))
        self.assertTrue(check(a,b))
        self.assertEqual(check(a,b),check(b,a))
        self.assertFalse(check(a,dict(b,platform="iOS")))
        self.assertFalse(check(a,dict(b,primary="A")))
        self.assertTrue(check(a,a))
        for policy in ("field_composition","aggregation"):
            self.assertFalse(check(dict(a,policy=policy),dict(b,policy=policy)))
        with self.assertRaises(ValueError):
            registrations(dict(revision="rev",stage="after-insert",active=[a]), "rev")
        with self.assertRaises(ValueError):
            registrations(dict(revision="old",stage="before-insert",active=[a]), "rev")

    def test_all_rules_have_a_real_probe_and_scope(self):
        import architecture_rules as audit
        rows = audit.validate_policy()
        self.assertEqual(sum(r["derived"] for r in rows), 6)
        self.assertTrue(all((gate.ROOT/p).is_file() for p in audit.protected_inputs(rows)))
        for corrupted in (rows[1:], rows + rows[-1:], [dict(rows[0], probes=["missing"]), *rows[1:]],
                          [dict(rows[0], remaining=""), *rows[1:]]):
            with self.assertRaises(ValueError):
                audit.validate_policy(corrupted)

    def test_skips_empty_suites_and_reduced_coverage_never_pass(self):
        from architecture_rules import verdict
        fixtures = {"node":"# tests 1\n# pass 1\n# skipped 0\n# todo 0\n# cancelled 0\n# fail 0\n",
                    "python":"Ran 1 test in 0.01s\nOK\n", "rust":"test result: ok. 1 passed; 0 failed; 0 ignored;"}
        for kind, output in fixtures.items():
            self.assertEqual("pass", verdict(kind,output,0,1)[0])
            self.assertEqual("incomplete", verdict(kind,output,0,2)[0])
            self.assertEqual("incomplete", verdict(kind,"",0,1)[0])
            self.assertNotEqual("pass", verdict(kind,output,1,1)[0])
        self.assertEqual("incomplete", verdict("python",fixtures["python"].strip()+" (skipped=1)",0,1)[0])
        self.assertEqual("incomplete", verdict("node",fixtures["node"].replace("skipped 0","skipped 1"),0,1)[0])

    def test_probes_cannot_certify_full_behavior(self):
        from architecture_rules import summarize
        row = dict(probes=["gate","storage"])
        self.assertEqual(summarize(row,{})["status"], "not-run")
        for v, status in (("pass","partial"),("fail","fail"),("incomplete","incomplete")):
            self.assertEqual(summarize(row,{"gate":{"status":"pass"},"storage":{"status":v}})["status"],status)


if __name__ == "__main__":
    unittest.main()
