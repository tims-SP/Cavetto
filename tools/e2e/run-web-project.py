#!/usr/bin/env python3
"""Run the public notes scaffold against an unpacked Web Preview development kit.

The application, state directory and browser profile are disposable. Input uses
Chromium's pointer and keyboard. CLI queries supply bounds and check the result.
No SDK module, helper or artifact is read from the source checkout.
"""
import argparse
from contextlib import contextmanager
import json
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright

from project_sdk import NotesProject, project_artifact, require, sha256, until


class Project(NotesProject):
    def __init__(self, args, temp, browser, *, existing=None):
        self.browser = browser
        super().__init__(args, temp, "web", [
            "bin/cavetto-web-bridge", "bin/cavetto-dev", "pkg/cavetto_spidermonkey.wasm",
            "pkg/cavetto_rune_web_host_bg.wasm", "pkg/cavetto_rune_web_host.js",
            "pkg/Inter-Regular.ttf", "pkg/Inter-Medium.ttf", "pkg/Inter-SemiBold.ttf", "pkg/Inter-LICENSE.txt",
            "pkg/cavetto_video.wasm", "pkg/cavetto_video.LICENSE.txt", "pkg/cavetto_video.RELINK.txt",
            "platforms/web/cavetto-foundation.js", "platforms/web/cavetto-video.js",
            "platforms/web/cavetto-video-static.js", "platforms/web/cavetto-video-worker.js",
            *(str(p.relative_to(args.dev_home)) for p in sorted((args.dev_home / "pkg/snippets").rglob("*.js"))),
            "platforms/web/cavetto-web-runtime.html", "platforms/web/cavetto-web-runtime.js",
            "platforms/web/cavetto-local-file.js", "platforms/web/cavetto-wasi.js",
            "platforms/web/cavetto-spidermonkey.js", "platforms/web/cavetto-spidermonkey-worker.js",
        ], {"browser": browser.version}, existing=existing)

    def state(self):
        with urlopen(self.url + "bridge/state", timeout=8) as response:
            data = json.load(response)
        require(not data["hostErrors"], str(data["hostErrors"])[:500])
        return data

    @staticmethod
    def engine_observation(state):
        reports = state["browserReports"]
        return dict(backend=reports.get("backend"), proof=reports.get("spiderMonkeyProof"),
                    renderer=reports.get("renderer"), generation=state["generation"], frame=state["frameSeq"])

    def wait_page(self, previous=None, *, control="save-note"):
        def painted():
            state = self.state()
            reports = state.get("browserReports") or {}
            if (reports.get("pageBootId") != previous and reports.get("workerBooted")
                    and state["nodeCount"] and state["frameSeq"] and state["sceneRevision"]):
                return state
            return None

        ready = until(painted, "the painted app", timeout=100)
        self.check_worker(replaced=previous is not None)
        self.node(control)
        latest = self.state()
        require(latest["browserReports"]["pageBootId"] == ready["browserReports"]["pageBootId"]
                and latest["generation"] == ready["generation"], "page changed while inspecting startup")
        return latest

    def check_worker(self, *, replaced):
        # Worker.terminate() is asynchronous. Pump Playwright while waiting
        # for the previous Worker to disappear, including on page refresh.
        previous = self.worker if replaced else None

        def sole_worker():
            require(self.page.evaluate(
                "crossOriginIsolated && document.querySelector('canvas[data-rune-canvas]')?.width > 0"),
                "missing isolated Web canvas")
            workers = self.page.workers
            require(all(w.url == self.url + "platforms/web/cavetto-spidermonkey-worker.js" for w in workers),
                    "unexpected Worker script")
            if len(workers) == 1 and workers[0] is not previous:
                return workers[0]

        self.worker = until(sole_worker, "exactly one new SpiderMonkey Worker and no previous Worker", timeout=10)
        require(self.page.evaluate("""!performance.getEntriesByType('resource').some(
            entry => new URL(entry.name).pathname.endsWith('/cavetto_video.wasm'))"""),
            "unexpected video reactor fetch in an ordinary SDK application")

    def check_boundaries(self):
        raw = self.ready.read_text()
        require(not self.ready.stat().st_mode & 0o077, "descriptor readable by other users")
        for key in ("token", "credential", "password", "projectTicket"):
            require(key.lower() not in raw.lower(), "secret exposed in descriptor")
        rejected = {}
        for name in ("bridge/source", "bridge/poll", "bridge/preview-inspector", "bridge/project/storage",
                     "bridge/project/picker", "bridge/project/inspect-source", "bridge/feed/parse", "bridge/reload",
                     "bridge/queue-cmd", "cavetto.json", "dist/app.debug.js"):
            post = name in ("bridge/project/storage", "bridge/project/picker", "bridge/feed/parse",
                            "bridge/project/inspect-source", "bridge/reload", "bridge/queue-cmd")
            request = Request(self.url + name, data=b"{}" if post else None,
                              headers={"Content-Type": "application/json"})
            try:
                with urlopen(request, timeout=5):
                    raise AssertionError(f"unexpected unauthenticated access to {name}")
            except HTTPError as error:
                expected = 403 if name.startswith("bridge/") else 404
                require(error.code == expected, f"expected {expected} at {name}, got {error.code}")
                rejected[name] = error.code
        self.record("access-control", rejected=rejected)

    @contextmanager
    def start(self, watch, *, control="save-note"):
        args = [self.root / "node_modules/.bin/cavetto-app", "dev", "--web"]
        if not watch:
            args.append("--no-watch")
        self.log = self.temp / ("watch.log" if watch else "restart.log")
        context = self.browser.new_context(viewport={"width": 1120, "height": 720})
        self.page = context.new_page()
        self.page.on("pageerror", lambda error: self.record("browser-error", error=str(error)[:300]))
        self.page.on("console", lambda message: print(message.text[:300]) if message.type == "error" else None)
        with self.log.open("w") as log:
            process = subprocess.Popen(args, env=self.env, cwd=self.root, stdout=log, stderr=subprocess.STDOUT)
        try:
            until(lambda: process.poll() is not None or self.ready.exists(), "Web Preview descriptor", timeout=180)
            require(process.poll() is None, "Web Preview exited before startup")
            self.url = json.loads(self.ready.read_text())["preview_url"]
            require(self.url.startswith("http://127.0.0.1:"), "unexpected preview origin")
            self.check_boundaries()
            if watch:
                # Catch failures both before the runtime can execute and
                # after it has acquired the controller lock.
                self.page.route("**/cavetto-local-file.js", lambda route: route.abort())
                self.page.route("**/bridge/state", lambda route: route.abort())
            self.page.goto(self.url, wait_until="domcontentloaded", timeout=90000)
            if watch:
                for pattern, hint in (("**/cavetto-local-file.js", "JavaScript modules"),
                                      ("**/bridge/state", "local preview host")):
                    self.page.get_by_text("Preview could not start", exact=True).wait_for()
                    require(hint in self.page.locator("#cavetto-startup-status").inner_text(),
                            f"missing startup guidance for {pattern}")
                    require(not self.state()["frameSeq"] and not self.page.workers,
                            "failed startup produced a frame or Worker")
                    require(self.page.locator("#cavetto-preview-hud").evaluate("e => e.inert"),
                            "failed startup enabled the preview controls")
                    self.page.unroute(pattern)
                    with self.page.expect_navigation(wait_until="domcontentloaded", timeout=90000):
                        self.page.get_by_role("link", name="Try again").click()
            state = self.wait_page(control=control)
            require(self.page.locator("#cavetto-startup").is_hidden(), "startup status obscures the first frame")
            require(not self.page.locator("#cavetto-preview-hud").evaluate("el => el.inert"), "HUD inactive")
            if watch:
                second = context.new_page()
                try:
                    second.goto(self.url, wait_until="domcontentloaded", timeout=90000)
                    second.get_by_text("Preview could not start", exact=True).wait_for()
                    require("already active" in second.locator("#cavetto-startup-status").inner_text(),
                            "second tab did not explain exclusive preview ownership")
                    require(self.state()["browserReports"]["pageBootId"] == state["browserReports"]["pageBootId"],
                            "second tab replaced the original page")
                finally:
                    second.close()
                    self.page.bring_to_front()
                self.record("startup-retried", missing_module=True, disconnected=True, extra_tab_blocked=True)
            self.record("started", watch=watch, **self.engine_observation(state),
                        fallback=state["browserReports"].get("gpuFallback"))
            yield
        except Exception as error:
            self.record("failed", error=type(error).__name__, exit_status=process.poll())
            if not self.page.is_closed():
                self.page.screenshot(path=self.output / "failure.png", timeout=15000)
            # The readiness line includes process details. Keep it out of evidence.
            lines = [line for line in self.log.read_text().splitlines() if not line.startswith("CAVETTO_")]
            print("\n".join(lines[-18:]), flush=True)
            raise
        finally:
            context.close()
            if process.poll() is None:
                process.send_signal(signal.SIGTERM)
                try:
                    process.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
        require(not self.ready.exists(), "stale Web Preview descriptor after normal stop")

    def pointer(self, public_id):
        bounds = self.node(public_id)["bounds"]
        canvas = self.page.locator("canvas[data-rune-canvas]").bounding_box()
        require(canvas is not None, "missing canvas")
        x = canvas["x"] + bounds["x"] + 0.5 * bounds["width"]
        y = canvas["y"] + bounds["y"] + 0.5 * bounds["height"]
        hit = self.page.evaluate(
            "([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", [x, y])
        require(hit, f"{public_id} covered at {x},{y}")
        self.page.mouse.click(x, y)

    def expect_value(self, text):
        def matches():
            self.state()
            item = self.query("note-input")
            return item and item.get("value") == text
        until(matches, "complete text accepted by the application", timeout=25)

    def next_generation(self, previous, *, control="save-note", inspect_reload=False):
        until(lambda: self.state()["generation"] == previous + 1, "a single generation change")
        self.node(control)
        if inspect_reload:
            toggle = self.page.locator("#cavetto-hud-inspector-btn")
            require(toggle.get_attribute("aria-expanded") == "true", "drawer closed before hot reload")
            revision = json.loads(Path(str(self.bundle) + ".manifest.json").read_text())["code_revision"]
            detail = self.control("inspect-node", "--id", control)
            require(detail["source"]["activeCodeRevision"] == revision, "inspector retained the old build")
            self.check_inspector_source(revision)
        self.check_map(control)
        self.check_worker(replaced=True)
        state = self.state()
        require(state["generation"] == previous + 1, "generation changed while inspecting reload")
        self.record("reloaded", worker_replaced=True, **self.engine_observation(state))

    def check_inspector_source(self, revision, *, keep_open=False):
        """Check the selected application location against the current JSX declaration."""
        toggle = self.page.locator("#cavetto-hud-inspector-btn")
        panel = self.page.locator("#cavetto-insp-source")
        if toggle.get_attribute("aria-expanded") != "true":
            toggle.click()
        require(panel.is_hidden() and not panel.text_content(), "stale inspector source")
        row = self.page.locator(".cavetto-tree-row").filter(has_text="#save-note")
        row.click(timeout=8000)
        self.page.locator("#cavetto-bounds-overlay.selected").wait_for(timeout=5000)
        lines = [i for i, line in enumerate(self.source.read_text().splitlines(), 1) if 'id="save-note"' in line]
        require(len(lines) == 1, "ambiguous save button declaration")
        code = panel.locator("code")
        code.wait_for(timeout=8000)
        require(code.inner_text() == f"src/main.tsx:{lines[0]}" and revision in panel.inner_text(),
                "wrong project, line or active revision in inspector")
        capture = self.output / f"inspect-{revision}.png"
        self.page.screenshot(path=capture)
        self.record("inspector-source", id="save-note", revision=revision, line=lines[0],
                    screenshot_sha256=sha256(capture))
        if not keep_open:
            toggle.click()
            require(panel.is_hidden() and not panel.text_content(), "source persisted after closing inspector")

    def check_watch_feedback(self, stage=None):
        """Verify the visible HUD independently from terminal and Worker diagnostics."""
        badge = self.page.locator("#cavetto-hud-watch")
        if stage is None:
            badge.wait_for(state="hidden", timeout=10000)
            require(not badge.text_content(), "stale failed save status")
            self.page.locator('#cavetto-host-error-banner[data-source="reload"]').wait_for(state="hidden")
            return
        label, explanation = {
            "build": ("Build failed", "previous build"),
            "reload": ("Reload failed", "could not reload automatically"),
        }[stage]
        badge.filter(has_text=label).wait_for(state="visible", timeout=50000)
        pill = self.page.locator("#cavetto-hud-pill")
        pill.click()
        help_text = self.page.locator("#cavetto-hud-watch-help")
        help_text.wait_for(state="visible")
        require(explanation in help_text.inner_text(), "missing failed save explanation")
        require(help_text.evaluate("""el => {
            const box = el.getBoundingClientRect();
            return document.elementFromPoint(box.left + 16, box.top + 14) === el;
        }"""), "another overlay covered the failed save explanation")
        self.page.screenshot(path=self.output / f"web-{stage}-failed.png")
        pill.click()

    def reload_button(self, *, busy=False):
        before = self.state()["generation"]
        self.page.locator("#cavetto-hud-pill").click()
        with self.page.expect_response(lambda res: res.url == self.url + "bridge/reload", timeout=50000) as reply:
            self.page.locator("#cavetto-hud-reload").click()
        require(reply.value.status == 200, "reload button did not reach runtime control")
        result = reply.value.json()
        require(result.get("ok") is (not busy), "unexpected reload outcome: " +
                str((result.get("error") or {}).get("code", "missing result")))
        self.page.wait_for_function("!document.getElementById('cavetto-hud-reload').disabled")
        self.page.locator("#cavetto-hud-pill").click()
        if busy:
            banner = self.page.locator("#cavetto-host-error-banner.visible")
            banner.wait_for()
            require("lease" in banner.inner_text().lower(), "lease refusal had no explanation")
            require(self.state()["generation"] == before, "button took over a live controller")
            self.page.locator("#cavetto-host-error-dismiss").click()
            self.record("button-respected-lease", generation=before)
        else:
            self.next_generation(before)
            self.record("button-reloaded", generation=before + 1)

    def preferences(self):
        """Exercise the same published JSX, decimal range and controls as Linux."""
        self.example("layout")
        with self.start(False, control="layout"):
            self.record("preferences-started", bundle_sha256=sha256(self.bundle))
            for control in ("layout", "picker", "zoom", "section"):
                self.check_map(control, reverse=True)
            self.page.screenshot(path=self.output / "layout.png")
            self.pointer("layout-line")
            self.expect_state("layout-line", "checked", True)
            for confirm in (False, True):
                self.pointer("picker-trigger")
                self.expect_state("picker-trigger", "expanded", True)
                self.expect_state("picker-option-line", "focused", True)
                self.page.keyboard.press("ArrowDown")
                self.expect_state("picker-option-page", "focused", True)
                self.expect_state("layout-line", "checked", True)
                self.page.screenshot(path=self.output / "listbox.png")
                self.page.keyboard.press("Enter" if confirm else "Escape")
                self.expect_state("picker-trigger", "expanded", False)
                self.expect_state("layout-page", "checked", confirm)
            self.record("shared-selection", skipped_disabled=True, escape_preserved=True)

            def value(expected):
                def matches():
                    current = (self.query("zoom") or {}).get("value")
                    return type(current) in (int, float) and current == expected
                until(matches, f"zoom = {expected}")

            value(1)
            initial = self.node("preview")["bounds"]["height"]
            bounds = self.node("zoom")["bounds"]
            canvas = self.page.locator("canvas[data-rune-canvas]").bounding_box()
            require(canvas is not None, "missing slider canvas")
            x, y = canvas["x"] + bounds["x"], canvas["y"] + bounds["y"]
            left, right = x + 4, x + bounds["width"] - 4
            middle = y + bounds["height"] / 2
            mouse = self.page.mouse
            mouse.click(left, middle)
            value(0.8)
            for key, expected in (("ArrowRight", 0.9), ("End", 1.55), ("ArrowLeft", 1.5)):
                self.page.keyboard.press(key)
                value(expected)
            self.pointer("zoom-inc")
            value(1.55)
            self.expect_state("zoom-inc", "enabled", False)
            require(self.node("preview")["bounds"]["height"] > initial, "slider did not resize the preview")
            self.page.screenshot(path=self.output / "maximum.png")

            def track(name):
                return self.page.screenshot(path=self.output / name, clip={
                    "x": x, "y": y + 3, "width": bounds["width"], "height": bounds["height"] - 6,
                })

            mouse.move(right, middle)
            original = track("track.png")
            mouse.down()
            try:
                mouse.move(left, middle, steps=6)
                until(lambda: track("drag.png") != original, "visible slider drag")
                value(1.55)
                self.page.keyboard.press("Escape")
                until(lambda: track("cancel.png") == original, "cancelled drag restored the initial pixels")
            finally:
                mouse.up()
            value(1.55)
            mouse.move(right, middle)
            mouse.down()
            try:
                mouse.move(left, middle, steps=6)
            finally:
                mouse.up()
            value(0.8)
            self.expect_state("zoom-dec", "enabled", False)
            require(track("minimum.png") != original, "slider did not move")
            self.pointer("section-notes")
            self.expect_state("section-notes", "selected", True)
            self.page.screenshot(path=self.output / "notes-tab.png")
            self.pointer("section-preview")
            self.expect_state("section-preview", "selected", True)
            require(self.node("preview")["bounds"]["height"] < initial,
                    "remounted preview lost the selected font size")
            self.record("preferences", decimal_steps=True, min_max=True, preview_resized=True,
                        drag_preview=True, escape_cancelled=True, drag_committed=True, tabs=True, remounted=True)
        self.record("passed", scenario="preferences")

    def media_preflight(self):
        # Test the installed CLI without writing to any file in the supplied kit.
        # Use a separate empty working directory so a broken preflight cannot
        # start a host or execute application code.
        with tempfile.TemporaryDirectory(dir=self.temp, prefix="incomplete web ") as local:
            kit = Path(local)
            (kit / "bin").symlink_to(self.home / "bin", target_is_directory=True)
            env = dict(self.env, CAVETTO_DEV_HOME=str(kit))
            probe = kit / "probe"
            probe.mkdir()
            cli = self.root / "node_modules/.bin/cavetto-app"
            decoder = kit / "pkg/cavetto_video.wasm"
            license_file = kit / "pkg/cavetto_video.LICENSE.txt"
            relink = kit / "pkg/cavetto_video.RELINK.txt"
            host = kit / "pkg/cavetto_rune_web_host_bg.wasm"
            absent = [decoder, license_file, relink]
            for name in self.report["versions"]:
                if name.startswith(("pkg/", "platforms/web/")) and kit / name not in absent:
                    target = kit / name
                    target.parent.mkdir(parents=True, exist_ok=True)
                    if name == "pkg/cavetto_spidermonkey.wasm":
                        # The worker is read-only throughout these probes.
                        try:
                            target.hardlink_to(self.home / name)
                            continue
                        except OSError:  # Read-only or separate filesystems.
                            pass
                    shutil.copyfile(self.home / name, target)

            def rejects(message):
                trial = subprocess.run([cli, "dev", "--web", "--no-watch"], cwd=probe, env=env,
                                       text=True, capture_output=True, timeout=30)
                require(trial.returncode != 0 and message in trial.stderr,
                        "missing preflight rejection for " + message)
                require(not (probe / ".cavetto").exists(), "invalid kit reached project initialization")

            for path in absent:
                rejects(path.name)
                shutil.copyfile(self.home / "pkg" / path.name, path)
            relink.write_text("  ")
            rejects("Empty redistribution notice")
            shutil.copyfile(self.home / "pkg" / relink.name, relink)
            empty_module = b"\x00asm\x01\x00\x00\x00"
            decoder.write_bytes(empty_module)
            rejects("Unsupported Web video decoder ABI")
            shutil.copyfile(self.home / "pkg" / decoder.name, decoder)
            host.write_bytes(empty_module)
            rejects("Missing subtitle timeline ABI")
            shutil.copyfile(self.home / "pkg" / host.name, host)
            binding = kit / "pkg/cavetto_rune_web_host.js"
            valid_js = binding.read_text()
            for name in ("export class CavettoCaptions", "export function cavetto_web_start"):
                binding.write_text(valid_js.replace(name, name.removeprefix("export ")))
                rejects("Missing Web JS binding")
            binding.write_text(valid_js.replace(", __wbg_init as default", ""))
            rejects("Missing Web JS binding default initializer")
            binding.write_text(valid_js)
            runtime = kit / "platforms/web/cavetto-web-runtime.js"
            source = runtime.read_text()
            for original, replacement in (
                    ("cavetto_web_start", "cavetto_web_removed"),
                    ("/pkg/cavetto_rune_web_host.js", "./cavetto_rune_web_host.js"),
                    ("import initWasm, {", "import initWasm, { CavettoOldCaptions,")):
                require(original in source, f"Missing Web runtime test target {original}")
                runtime.write_text(source.replace(original, replacement))
                rejects("Web Preview ABI drift")
        self.record("preflight-rejections", missing=[p.name for p in absent],
                    blank_relink=True, decoder_abi=True, caption_abi=True, runtime_abi=True, js_host=True,
                    js_captions=True, js_init=True, host_url=True, unknown_import=True)

    def scenario(self):
        release = project_artifact(self, "release")
        self.media_preflight()
        text = "Cavetto-42"
        native = self.ready.with_name("native-runtime-ready.json")
        native.parent.mkdir(mode=0o700, exist_ok=True)
        native.write_text("owned by another launcher")
        config = self.root / "cavetto.json"
        original = config.read_text()
        with self.start(True):
            self.status("No saved note")
            debug = project_artifact(self, "debug")
            require(all(release[key] == debug[key] for key in ("source_sha256", "config_sha256")),
                    "debug and release came from different application sources")
            self.check_inspector_source(debug["revision"])
            require(self.check_map() == debug["revision"] == "rev-" + debug["bundle_sha256"][:12],
                    "different debug bundle in the running application")
            self.record("same-source", source_sha256=debug["source_sha256"], config_sha256=debug["config_sha256"],
                        release_sha256=release["bundle_sha256"], debug_sha256=debug["bundle_sha256"])
            self.check_map("note-input")
            self.check_map("note-status")
            self.pointer("note-input")
            self.page.keyboard.type(text, delay=12)
            self.status("Unsaved changes")
            self.expect_value(text)
            self.page.keyboard.insert_text(" 笔记")
            text += " 笔记"
            self.expect_value(text)
            self.record("typed", fast_keys=10, unicode_insert=True)
            self.pointer("save-note")
            self.status("Saved")
            self.page.screenshot(path=self.output / "saved.png")
            first = self.state()
            self.page.reload(wait_until="domcontentloaded", timeout=90000)
            refreshed = self.wait_page(first["browserReports"]["pageBootId"])
            self.record("refreshed", worker_replaced=True, **self.engine_observation(refreshed))
            require(refreshed["frameSeq"] > first["frameSeq"], "frame sequence moved backwards")
            self.status("Restored")
            require(self.node("note-input")["value"] == text, "refresh lost persisted text")
            self.record("saved-and-restored", length=len(text))
            generation = refreshed["generation"]
            previous = self.source.read_text()
            cursor = self.watch_result("idle")
            self.source.write_text(previous + "\nconst broken: = ;\n")
            failed = self.watch_result("build_failed", after=cursor, revision=debug["revision"])
            self.status("Restored")
            require(self.state()["generation"] == generation, "failed build replaced a running VM")
            self.check_watch_feedback("build")
            self.record("build-rejected", generation=generation, visible_warning=True,
                        screenshot_sha256=sha256(self.output / "web-build-failed.png"))
            broken = previous.replace("mount(Notes);", 'throw new Error("Test candidate rejected");')
            require(broken != previous, "unknown notes entry point")
            self.source.write_text(broken)
            rejected = self.watch_result("reload_failed", after=failed, revision=debug["revision"])
            self.check_watch_feedback("reload")
            require(self.state()["generation"] == generation, "bad candidate displaced the active Worker")
            self.status("Restored")
            self.expect_value(text)
            self.record("reload-rejected", generation=generation,
                        screenshot_sha256=sha256(self.output / "web-reload-failed.png"))
            updated = previous.replace('"Restored"', '"Restored v2"')
            require(updated != previous, "unknown notes template")
            self.source.write_text(updated)
            self.next_generation(generation)
            self.check_watch_feedback()
            self.status("Restored v2")
            self.watch_result("reloaded", after=rejected)
            config.write_text(json.dumps({**json.loads(original), "permissions":[]}))
            self.next_generation(generation + 1)
            self.status("Storage unavailable")
            self.check_capabilities([])
            self.record("storage-declaration-removed", message=self.node("note-status")["name"])
            config.write_text(original)
            self.next_generation(generation + 2)
            self.status("Restored v2")
            self.check_capabilities(["storage.app"])
            require(self.node("note-input")["value"] == text, "permission change lost persisted data")
        with self.start(False):
            self.status("Restored v2")
            require(self.node("note-input")["value"] == text, "host restart lost persisted data")
            self.record("restarted")
            self.reload_button()
            self.status("Restored v2")
            require(self.node("note-input")["value"] == text, "HUD reload lost persisted data")
        with self.start(False):
            self.status("Restored v2")
            generation = self.state()["generation"]
            self.control("acquire", "--ttl-secs", "60")
            self.reload_button(busy=True)
            mapping = Path(str(self.bundle) + ".map")
            mapping.write_text("{}")
            problem = self.control("app", "reload", rejected=True)
            require(self.state()["generation"] == generation, "invalid map replaced a running VM")
            self.status("Restored v2")
            self.record("stale-map-rejected", reason=str(problem)[:300])
            self.source.write_text(updated.replace('"Restored v2"', '"Restored v3"'))
            self.run(["npm", "run", "build", "--", "--profile=debug"])
            self.control("acquire", "--ttl-secs", "60")
            self.control("app", "update-reload", "--source-file", self.bundle)
            self.next_generation(generation)
            self.status("Restored v3")
            self.page.screenshot(path=self.output / "updated.png")
        require(native.read_text() == "owned by another launcher", "Web launch modified native descriptor")
        # Reuse the same user, SDK installation and application ID at a
        # second project path. It must not see the first project's note.
        self.root = shutil.copytree(self.root, self.temp / "copy", symlinks=True,
                                    ignore=shutil.ignore_patterns(".cavetto"))
        self.ready = self.root / ".cavetto/web-runtime-ready.json"
        self.source = self.root / "src/main.tsx"
        self.bundle = self.root / "dist/app.debug.js"
        with self.start(False):
            self.status("No saved note")
            self.expect_value("")
            self.record("project-isolation", separate_workspace=True, native_preserved=True)
            lease = self.control("acquire", "--ttl-secs", "60")
            denied = self.control("--lease-epoch", str(lease["lease_epoch"]), "invoke", "note-status",
                                  "--action", "click", rejected=True)
            require("NO_LISTENER" in str(denied), f"unexpected rejection for an unbound label: {denied}")
            self.status("No saved note")
            self.record("unbound-label-rejected")
            # Synthetic host input goes through Rune's focused editor. A
            # dispatched DOM key alone cannot establish that a field changed.
            typed = "CLI 笔记 42"
            reply = self.control("--lease-epoch", str(lease["lease_epoch"]), "act", "note-input",
                                 "--action", "type", "--value", typed)
            outcome = reply["outcome"]
            require(outcome["route"] == "host_input" and outcome["listenerInvoked"] and
                    outcome["routedPublicId"] == "note-input" and outcome["sceneCommitted"],
                    f"missing editor callback: {outcome}")
            self.expect_value(typed)
            self.status("Unsaved changes")
            # An invalid locator must never fall back to this focused field.
            self.control("--lease-epoch", str(lease["lease_epoch"]), "act", "note-status",
                         "--action", "type", "--value", "must not appear", rejected=True)
            self.expect_value(typed)
            self.record("host-input-typed", unicode_insert=True)
            # Each direct framework edit must advance this field's input epoch.
            for value in ("First direct edit", "Second direct edit"):
                reply = self.control("--lease-epoch", str(lease["lease_epoch"]), "invoke", "note-input",
                                     "--action", "input", "--value", value)
                require(reply["outcome"]["route"] == "framework_invoke", "unexpected framework route")
                self.expect_value(value)
            self.record("framework-invoked", successive_edits=2)
        self.record("passed")


def ime_scenario(args, temp, playwright):
    """Use a real Chromium editor and the same XTEST sequence as the native project."""
    from dev_credentials import control_env
    from project_ime import compose_pinyin, pinyin
    from project_x11 import desktop, X11

    with desktop(temp, control_env()) as env, pinyin(temp, env):
        # Chromium uses the GTK frontend. The native Rune window uses XIM.
        browser = playwright.chromium.launch(
            executable_path=args.executable, headless=False, env=dict(env, GTK_IM_MODULE="fcitx"),
            args=["--ozone-platform=x11", "--gtk-version=3"],
        )
        try:
            project = Project(args, temp, browser)
            with project.start(False):
                project.status("No saved note")
                project.page.bring_to_front()
                project.pointer("note-input")
                session = browser.new_browser_cdp_session()
                try:
                    processes = session.send("SystemInfo.getProcessInfo")["processInfo"]
                    pid, = [p["id"] for p in processes if p["type"] == "browser"]
                finally:
                    session.detach()
                window = X11(env, pid)
                prefix = "Hello "
                window.type(prefix, delay=150)
                project.expect_value(prefix)
                text = compose_pinyin(window, project.output, prefix, project.expect_value, project.record)
                project.pointer("save-note")
                project.status("Saved")
                window.screenshot(project.output / "saved.png")
                project.reload_button()
                project.status("Restored")
                project.expect_value(text)
                window.screenshot(project.output / "restored.png")
                project.record("ime-restored", input="X11 XTEST", ime="fcitx5-pinyin-gtk3",
                               captures={p.name: sha256(p) for p in sorted(project.output.glob("*.png"))})
        finally:
            browser.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, required=True)
    parser.add_argument("--dev-home", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--ime", action="store_true", help="run the X11 Fcitx5 GTK3 Pinyin scenario")
    mode.add_argument("--preferences", action="store_true", help="exercise the SDK reading preferences example")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="cavetto-browser-") as scratch, sync_playwright() as playwright:
        if args.ime:
            ime_scenario(args, Path(scratch), playwright)
            return
        browser = playwright.chromium.launch(executable_path=args.executable)
        try:
            project = Project(args, Path(scratch), browser)
            if args.preferences:
                project.preferences()
            else:
                project.scenario()
        finally:
            browser.close()


if __name__ == "__main__":
    main()
