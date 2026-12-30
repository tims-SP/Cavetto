"""Exercise the standalone Web acceptance fixture and its storage assertions."""
from copy import deepcopy
import hashlib
import importlib
import importlib.util
import json
from pathlib import Path
import shutil
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
from xml.etree import ElementTree

TOOLS = Path(__file__).resolve().parents[1]
HAS_PLAYWRIGHT = importlib.util.find_spec("playwright") is not None
CHROMIUM = shutil.which("chromium")

if HAS_PLAYWRIGHT:
    with patch.object(sys, "path", [str(TOOLS), str(TOOLS / "e2e"), *sys.path]):
        runner = importlib.import_module("run-web-article-pair-removal")
        package_web = importlib.import_module("package_web")


@unittest.skipUnless(HAS_PLAYWRIGHT, "Web acceptance requires Playwright")
class ArticlePairTests(unittest.TestCase):
    def test_cold_observers_keep_the_existing_business_page_with_a_blank_last_tab(self):
        origin = "http://127.0.0.1:49627/"
        page, blank = Mock(url=origin), Mock(url="about:blank")
        context = Mock(pages=[page, blank])
        view = runner.ArticlePairCanvas(runner.business_page(context, origin), {})
        self.assertIs(view.page, page)
        page.evaluate_handle.assert_called_once_with(
            "async url => (await import(url)).cavetto_web_snapshot",
            origin + "pkg/cavetto_rune_web_host.js")
        runner.observe_storage(view.page)
        page.evaluate.assert_called_once_with(runner.OBSERVE, [
            origin + "cavetto-foundation.js", [article.file for article in runner.ARTICLES],
        ])
        blank.evaluate_handle.assert_not_called()
        blank.evaluate.assert_not_called()

    def test_cold_selection_rejects_an_ambiguous_business_page(self):
        origin = "http://127.0.0.1:49627/"
        first, second = Mock(url=origin), Mock(url=origin)
        with self.assertRaisesRegex(AssertionError, "isolated business page"):
            runner.business_page(Mock(pages=[first, second]), origin)
        first.close.assert_not_called()
        second.close.assert_not_called()

    def resume_fixture(self):
        first, second = runner.ARTICLES
        origin, profile = "http://127.0.0.1:49627/", Path("/isolated-profile")
        a = {"kind": "article", "id": first.digest}
        b = {"kind": "article", "id": second.digest}
        files = [first.file, second.file]
        journal = {"result": second.receipt}
        saved = {"phase": "saved", "offline": False, "files": files, "journal": journal,
                 "board": {"version": 2, "entries": [b, a]}}
        removed = {"phase": "removed-b", "offline": True, "files": files, "journal": journal,
                   "board": {"version": 2, "entries": [a]}, "writes": []}
        observed = {**removed, "contents": {item.file: list(item.export) for item in runner.ARTICLES}}
        previous = {"siteInputs": {"index.html": "site"},
                    "rssSha256": hashlib.sha256(runner.paired_feed()).hexdigest(),
                    "articles": [item.receipt for item in runner.ARTICLES],
                    "storage": {"OPFS": {"origin": origin, "sessions": [saved, removed]}}}
        return origin, profile, previous, observed

    def test_resume_refuses_a_different_site_origin_or_removed_reference(self):
        origin, profile, previous, _ = self.resume_fixture()
        inputs = previous["siteInputs"]
        with self.assertRaisesRegex(AssertionError, "site inputs changed"):
            runner.resume_checkpoint(previous, "OPFS", {}, profile)
        with self.assertRaisesRegex(AssertionError, "origin changed"):
            runner.resume_checkpoint(previous, "OPFS", inputs, profile, "http://127.0.0.1:49628/")
        saved_backend = previous["storage"]["OPFS"]
        del saved_backend["origin"]
        with self.assertRaisesRegex(AssertionError, "origin changed or missing"):
            runner.resume_checkpoint(previous, "OPFS", inputs, profile)
        self.assertEqual(runner.resume_checkpoint(previous, "OPFS", inputs, profile, origin)[0], origin)
        saved_backend["sessions"][1]["board"]["entries"] = saved_backend["sessions"][0]["board"]["entries"][:1]
        with self.assertRaisesRegex(AssertionError, "unexpected durable Board references"):
            runner.resume_checkpoint(previous, "OPFS", inputs, profile, origin)

    def test_removed_checkpoint_reopens_offline_without_saving_or_removing_again(self):
        origin, profile, previous, observed = self.resume_fixture()
        resume = runner.resume_checkpoint(previous, "OPFS", previous["siteInputs"], profile)
        page, blank = Mock(url=origin), Mock(url="about:blank")
        page.goto.return_value = SimpleNamespace(ok=True, from_service_worker=True)
        context = Mock(pages=[blank, page], browser=SimpleNamespace(version="probe"))
        engine = Mock()
        engine.launch_persistent_context.return_value = context
        args = SimpleNamespace(executable="chromium", profile_dir=profile)
        report = {}
        with (
            patch.object(runner.product, "serve") as serve,
            patch.object(runner, "save_both") as save,
            patch.object(runner, "remove_second") as remove,
            patch.object(runner, "read_survivor") as read,
            patch.object(runner, "observe_storage", return_value=observed),
            patch.object(runner.ArticlePairCanvas, "click", autospec=True) as click,
        ):
            runner.run_backend(engine, args, "OPFS", profile, Path("/evidence"), report, resume)
        self.assertTrue(engine.launch_persistent_context.call_args.kwargs["offline"])
        page.goto.assert_called_once_with(origin, wait_until="domcontentloaded")
        blank.goto.assert_not_called()
        serve.assert_not_called()
        save.assert_not_called()
        remove.assert_not_called()
        read.assert_called_once()
        self.assertIs(read.call_args.args[0].page, page)
        click.assert_called_once_with(read.call_args.args[0], "nav-files", "file-storage", "OPFS")
        context.close.assert_called_once()
        self.assertEqual(report["OPFS"]["resumedAfter"], "removed-b")
        self.assertEqual([item["phase"] for item in report["OPFS"]["sessions"]],
                         ["saved", "removed-b", "reopened-a"])

    def test_feed_has_two_selectable_articles_with_the_same_title_and_link(self):
        items = ElementTree.fromstring(runner.paired_feed()).findall("channel/item")
        self.assertEqual(len(items), 2)
        self.assertEqual([item.findtext("title") for item in items], ["Autumn"] * 2)
        self.assertEqual([item.findtext("link") for item in items],
                         ["https://example.invalid/reading/autumn"] * 2)
        self.assertEqual([item.findtext("guid") for item in items], ["autumn-a", "autumn-b"])
        self.assertEqual([item.findtext("description") for item in items],
                         ["Leaves in the river.", "Leaves along the bank."])
        self.assertEqual([article.export for article in runner.ARTICLES], [
            b"Autumn\nhttps://example.invalid/reading/autumn\n\nLeaves in the river.\n",
            b"Autumn\nhttps://example.invalid/reading/autumn\n\nLeaves along the bank.\n",
        ])
        self.assertEqual(len({article.file for article in runner.ARTICLES}), 2)

    def test_packaged_manifest_string_is_decoded_and_source_digest_is_checked(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            dist, site = root / "dist", root / "site"
            dist.mkdir()
            for name in package_web.APPS:
                source = f"// Packager format probe for {name}".encode()
                digest = hashlib.sha256(source).hexdigest()
                (dist / f"{name}.js").write_bytes(source)
                (dist / f"{name}.js.manifest.json").write_text(json.dumps({
                    "artifact_id": f"{name}:release", "artifact_digest": digest,
                    "code_revision": "rev-" + digest[:12], "framework": name,
                    "build_profile": "release", "artifact_format": "source_js",
                    "sourcemap_file": None, "sourcemap_digest": None,
                    "modules": [{"module_id": name, "digest": digest,
                                 "hmr_accepted": False, "state_policy": "reset"}],
                }))
            (site / "pkg").mkdir(parents=True)
            verifier = root / "verifier.wasm"
            verifier.write_bytes(b"\x00asm\x01\x00\x00\x00")
            package_web.stage_applications(dist, site / "apps", verifier)
            for name in ("_headers", "index.html", "offline.js", "cavetto-foundation.js",
                         "pkg/cavetto_rune_web_host.js", "pkg/cavetto_rune_web_host_bg.wasm",
                         "pkg/cavetto_spidermonkey.wasm"):
                (site / name).touch()

            self.assertIn("apps/feed-reader.js.json", runner.site_identity(site))
            bundle = site / "apps/feed-reader.js.json"
            payload = json.loads(bundle.read_bytes())
            payload["source"] += " changed after packaging"
            bundle.write_text(json.dumps(payload))
            with self.assertRaisesRegex(AssertionError, "apps/feed-reader"):
                runner.site_identity(site)

    def test_cold_acceptance_rejects_changed_bytes_files_and_writes(self):
        first, second = runner.ARTICLES
        baseline = {
            "files": [first.file, second.file],
            "contents": {article.file: list(article.export) for article in runner.ARTICLES},
            "journal": {"intent": {"file": second.file}, "result": second.receipt},
            "writes": [Path(first.file).name, Path(second.file).name, "last-save.json"],
        }
        runner.check_exports(baseline)
        cold = deepcopy(baseline)
        cold["writes"] = []
        runner.check_exports(cold, baseline)
        for change, message in (
            ({"files": [first.file]}, "file set"),
            ({"files": [first.file, second.file, "Documents/extra.txt"]}, "file set"),
            ({"contents": {first.file: list(second.export), second.file: list(first.export)}}, "export bytes"),
            ({"writes": [Path(second.file).name]}, "unexpected export"),
            ({"writes": ["last-save.json"]}, "unexpected export"),
            ({"journal": {"intent": {"file": first.file}, "result": second.receipt}}, "save journal changed"),
        ):
            with self.subTest(message=message, change=change), self.assertRaisesRegex(AssertionError, message):
                runner.check_exports({**cold, **change}, baseline)
        with self.assertRaisesRegex(AssertionError, "writer was not observed"):
            runner.check_exports({**baseline, "writes": baseline["writes"][:-1]})

    def test_intact_exports_do_not_hide_wrong_durable_board_references(self):
        first, second = runner.ARTICLES
        a = {"kind": "article", "id": first.digest}
        b = {"kind": "article", "id": second.digest}
        baseline = {
            "files": [first.file, second.file],
            "contents": {article.file: list(article.export) for article in runner.ARTICLES},
            "journal": {"result": second.receipt},
            "writes": [],
        }
        for articles, correct, wrong in (
            ((second, first), [b, a], [a, b]),
            ((first,), [a], [b]),
        ):
            with self.subTest(expected=correct):
                def snapshot(entries):
                    return {**baseline, "board": {"version": 2, "entries": entries}}

                runner.check_snapshot(snapshot(correct), articles, baseline)
                with self.assertRaisesRegex(AssertionError, "unexpected durable Board references"):
                    runner.check_snapshot(snapshot(wrong), articles, baseline)

    @unittest.skipUnless(CHROMIUM, "storage instrumentation smoke requires Chromium")
    def test_observer_tracks_real_browser_storage_writes_per_backend(self):
        paths = [article.file for article in runner.ARTICLES] + ["last-save.json", "board.json"]
        origin = "http://127.0.0.1:49627/"
        probe = """async ({backend, paths}) => {
          if (backend === "OPFS") {
            const root = await navigator.storage.getDirectory();
            for (const path of paths) {
              const [dir, name] = path.split("/");
              const parent = name ? await root.getDirectoryHandle(dir, {create:true}) : root;
              const handle = await parent.getFileHandle(name || dir, {create:true});
              const stream = await handle.createWritable();
              await stream.write(path);
              await stream.close();
            }
            const file = await (await root.getDirectoryHandle("Documents")).getFileHandle(paths[0].split("/")[1]);
            return (await file.getFile()).text();
          }
          const pending = request => new Promise((resolve, reject) => {
            request.onsuccess = () => resolve(request.result);
            request.onerror = () => reject(request.error);
          });
          const request = indexedDB.open("article-pair-observer", 1);
          request.onupgradeneeded = () => request.result.createObjectStore("probe");
          const db = await pending(request);
          try {
            const store = db.transaction("probe", "readwrite").objectStore("probe");
            for (const path of paths) {
              if (path.startsWith("Documents/")) store.add(path, path);
              else store.put(path, path);
            }
            return await pending(store.get(paths[0]));
          } finally { db.close(); }
        }"""
        with runner.sync_playwright() as playwright:
            browser = playwright.chromium.launch(executable_path=CHROMIUM)
            try:
                for backend in runner.BACKENDS:
                    with self.subTest(backend=backend), browser.new_context() as context:
                        context.add_init_script(runner.offer.WATCH)
                        context.route(origin, lambda route: route.fulfill(body="<title>Storage observer</title>"))
                        page = context.new_page()
                        page.goto(origin)
                        self.assertEqual(page.evaluate("window.offerWrites"), [])
                        self.assertEqual(page.evaluate(probe, {"backend": backend, "paths": paths}), paths[0])
                        self.assertEqual(page.evaluate("window.offerWrites"),
                                         [Path(path).name for path in paths[:-1]])
            finally:
                browser.close()


if __name__ == "__main__":
    unittest.main()
