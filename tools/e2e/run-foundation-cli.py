#!/usr/bin/env python3
"""Drive real Rune + SpiderMonkey from Dev CLI, then verify actual files."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
import re
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlsplit
import xml.etree.ElementTree as ET

if __package__:
    from .dev_credentials import control_env, control_failure
    from .core_matrix import read_matrix
else:
    from dev_credentials import control_env, control_failure
    from core_matrix import read_matrix


@contextmanager
def running(command, **kwargs):
    proc = subprocess.Popen(command, **kwargs)
    try:
        yield proc
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def until(check, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.05)
    raise TimeoutError(f"Condition not satisfied: {check}")


def reveal_cleanup(cli, query, before_y):
    """Expose a fully clipped Files action without treating an absent control as clipped."""
    button = until(lambda: query("storage-cleanup-caches"))
    if button.get("bounds"):
        return None
    # The center belongs to the mounted app. The left padding belongs to
    # Shell's scroll viewport, which must handle the input and paint a frame.
    result = cli("act", "app-surface", "--anchor", "left", "--action", "scroll",
                 "--value", "[0,-180]")["outcome"]
    assert result["requestedTarget"] == result["routedPublicId"] == "app-surface", result
    assert result["route"] == "host_input" and result["eventDispatched"] is True, result
    assert result["frameChanged"] is True, result
    bounds = until(lambda: (query("storage-sync-status") or {}).get("bounds"))
    assert bounds["y"] < before_y, (before_y, bounds)
    return {"before_y": before_y, "after_y": bounds["y"]}


def verify_storage_rejections(cli, read_file, *, preview, document, archive):
    """Check the runtime's refusal and both saved files after each request."""
    commands = {"sync-status": ("sync-status",)}
    if preview:
        # These scopes can delete retained data on a native host.
        for scope in ("retained", "retained_app_sandbox"):
            commands[scope] = ("cleanup", "--scope", scope, "--app", "images")
    checked = {}
    for name, command in commands.items():
        try:
            cli("storage", *command)
        except RuntimeError as error:
            if getattr(error, "storage_unsupported", False) is not True:
                raise
        else:
            raise AssertionError(f"Expected UNSUPPORTED_CAPABILITY for storage {name}")
        for folder, (path, expected) in (("Documents", document), ("Archive", archive)):
            if read_file(path) != expected:
                raise AssertionError(f"{folder} article changed after storage {name}")
        checked[name] = "UNSUPPORTED_CAPABILITY"
    return checked


def verify(args, env, root, browser=None, *, driver=None):
    env = control_env(base=env)
    web_listen = "127.0.0.1:0"
    page = None
    device = None
    session = None
    endpoint = None
    if args.android_serial or args.ios_udid:
        from foundation_mobile import MobileRun, TestDevice
        device = TestDevice(args)
        if device.android and (args.task or args.android_system):
            if device.execute("shell", "getprop", "ro.kernel.qemu").strip() != b"1":
                raise RuntimeError("Use a fresh emulator for the Android system and contention checks")
    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    (out / "report.json").unlink(missing_ok=True)
    if device:
        session = MobileRun(out, device.platform)
    ready = root / "ready.json"
    launcher = getattr(args, "packaged_start", None)
    if launcher:
        if not browser or args.signed or device or args.profile != "release":
            raise ValueError("The Web Preview launcher requires a browser and release bundles")
        env["XDG_DATA_HOME"] = str(root.resolve())
        ready = root / "cavetto-core-dev" / "web" / "ready.json"
    storage = root / "apps" / "foundation"
    host_options = ["--data-dir", root]
    # The manifest requests Node support. It cannot authorize itself.
    selected = getattr(args, "node_compat", None)
    if selected:
        host_options.append("--node-compat=" + selected[0])
    library = "cavetto-foundation"
    install = None
    if args.signed:
        from foundation_install import Installation
        install = Installation(args.cli, root)
        host_options = install.options
        storage = install.registry / "data" / install.identity / "apps" / "foundation"
        library += "-" + install.identity
    bundle = "dist/shell.js" if args.profile == "release" else f"dist/shell.{args.profile}.js"
    epoch = None
    trace = []
    snapshots = {}
    active_target = None
    system_flow = None
    navigation = None
    ink = None
    task_watch = None
    input_times = []
    boots = []
    indicators = {}
    blank_frames = {}
    storage_rejections = None

    def cli(*command):
        options = (["--endpoint", endpoint] if device
                   else ["--ready-file", ready])
        if epoch:
            options.extend(["--lease-epoch", str(epoch)])
        timeout = 45 if command == ("app", "reload") else 30
        if command == ("storage", "sync-status"):
            timeout = 15
        proc = subprocess.run([args.cli, *options, *command], text=True,
                              capture_output=True, timeout=timeout,
                              env=control_env(device.token, base=env) if device else env)
        if proc.returncode:
            raise control_failure(command[0], proc)
        response = json.loads(proc.stdout)
        assert response["ok"], response
        return response.get("data", {})

    engine_checks = []

    def check_engine():
        target = cli("engine", "--expect", "spidermonkey")
        assert cli("debug", "targets")["targets"] == [target], target
        assert target["engine"] == "spidermonkey" and target["framework"] == "foundation", target
        assert target["engine_version"].startswith("JavaScript-C"), target
        assert target["execution_mode"] == ("web-wasi-worker" if browser else "native-window"), target
        assert target["backend"] == "rune", target
        assert "hermes_engine_digest" not in target and "bytecode_version" not in target
        if browser:
            assert target["engine_version"] == boots[-1]["engine"]
        engine_checks.append({key: target[key] for key in ("engine", "engine_version", "execution_mode", "backend")})

    def query(name):
        data = cli("query", "--id", name)
        matches = data.get("matches", [])
        return matches[0] if data["boundsConsistent"] and len(matches) == 1 else None

    def node(name, timeout=10):
        def painted():
            hit = query(name)
            if hit and hit.get("bounds"):
                return hit
        try:
            match = until(painted, timeout)
        except TimeoutError as error:
            raise TimeoutError(f"No painted bounds for {name}") from error
        bounds = match["bounds"]
        assert bounds["width"] > 0 and bounds["height"] > 0, (name, bounds)
        assert bounds["x"] >= 0 and bounds["x"] + bounds["width"] <= args.width + 1, (name, bounds)
        return match

    def indicator(name):
        def settled():
            hit = query("indicator-" + name)
            if hit and abs(hit["bounds"]["width"] - 34) <= 1:
                return hit["bounds"]["width"]
        indicators[name] = until(settled)

    def dispatch_click(name, control, *, point=None):
        bounds = control["bounds"]
        assert bounds["y"] >= 0 and bounds["y"] + bounds["height"] <= args.height, (name, bounds)
        started = time.monotonic()
        locator = [name] if point is None else ["--point", f"{point[0]},{point[1]}"]
        result = cli("act", *locator, "--action", "click")["outcome"]
        input_times.append(round(1000 * (time.monotonic() - started), 2))
        trace.append([name, result["sceneRevision"]])
        return result

    def click(name):
        result = dispatch_click(name, node(name))
        assert result["routedPublicId"] == name and result["route"] == "host_input", result
        assert result["listenerInvoked"] and result["sceneCommitted"], result
        if session:
            session.routed(result, input_times[-1])
        return result

    def capture(name):
        path = out / (name + ".png")
        if device:
            metrics = device.screenshot(path)
            snapshots[name] = {"sha256":hashlib.sha256(path.read_bytes()).hexdigest(),
                               "capture":"adb" if device.android else "simctl", **metrics}
            session.captured(name, snapshots[name])
            return
        # A layout callback can precede the X11 swap. Inspect the real
        # readback and retain the first blank frame if that happens.
        def ready_frame():
            data = cli("capture", "--out", str(path))
            raw = path.read_bytes()
            assert raw.startswith(b"\x89PNG")
            assert data["artifact"]["sha256"] == hashlib.sha256(raw).hexdigest()
            if len(raw) > 2000:
                from PIL import Image, ImageStat
                with Image.open(path) as image:
                    dev = max(ImageStat.Stat(image.convert("RGB")).stddev)
                if dev >= 1:
                    artifact = data["artifact"]
                    snapshots[name] = {"sha256":artifact["sha256"], "capture":"dev-cli",
                                       "generation":artifact["generation_id"], "stddev":round(dev,2)}
                    return True
            if name not in blank_frames:
                (out / ("blank-" + name + ".png")).write_bytes(raw)
            blank_frames[name] = blank_frames.get(name, 0) + 1
            return False
        until(ready_frame, 8)

    def receipt():
        # An empty receipt has zero text height until a terminal outcome.
        hit = query("file-receipt")
        value = hit and hit.get("value")
        result = json.loads(value) if value else None
        if result:
            bounds = hit["bounds"]
            assert bounds["width"] > 0 and bounds["height"] > 0, bounds
            assert 0 <= bounds["x"] <= args.width + 1 - bounds["width"], bounds
        return result

    @contextmanager
    def desktop_host():
        nonlocal epoch
        epoch = None
        ready.unlink(missing_ok=True)
        log_path = out / "host.log"
        offset = log_path.stat().st_size if log_path.exists() else 0
        with log_path.open("a") as log, running([
            args.host, "--feed", args.feed, "--framework", "foundation",
            "--profile", args.profile, "--bundle", bundle,
            "--listen", "127.0.0.1:0", "--ready-file", ready, *host_options,
            "--width", str(args.width), "--height", str(args.height),
        ], env=env, stdout=log, stderr=subprocess.STDOUT) as process:
            until(lambda: ready.exists() or process.poll() is not None, 30)
            assert ready.exists(), log_path.read_bytes()[offset:][-1000:].decode(errors="replace")
            epoch = cli("acquire", "--role", "controller")["lease_epoch"]
            check_engine()
            node("nav-home", timeout=45)
            yield process

    @contextmanager
    def web_host():
        nonlocal epoch, page, web_listen
        epoch = None
        if launcher:
            assert not ready.exists(), "The packaged launcher left an obsolete connection file"
        else:
            ready.unlink(missing_ok=True)
        log_path = out / "host.log"
        offset = log_path.stat().st_size if log_path.exists() else 0
        source = [] if getattr(args, "default_feed", False) else ["--feed", args.feed]
        command = [launcher] if launcher else [
            args.web_bridge, *source, "--framework", "foundation",
            "--bundle", bundle, "--web-listen", web_listen,
            "--ready-file", ready, *host_options,
        ]
        with log_path.open("a") as log, running(
            command, cwd=root if launcher else None, env=env, stdout=log, stderr=subprocess.STDOUT
        ) as process:
            until(lambda: ready.exists() or process.poll() is not None, 30)
            assert ready.exists(), log_path.read_bytes()[offset:][-1000:].decode(errors="replace")
            url = json.loads(ready.read_text())["preview_url"]
            web_listen = urlsplit(url).netloc
            if launcher:
                assert web_listen == "127.0.0.1:8788", "Unexpected Web Preview launch origin"
            page = browser.new_page()
            page.on("pageerror", lambda e: print("page error", e))
            page.on("console", lambda m: print(m.text[:300]) if m.type == "error" else None)
            try:
                started = time.monotonic()
                page.goto(url)
                last_state = {}
                def booted():
                    nonlocal last_state
                    live = page.evaluate("async () => (await fetch('/bridge/state')).json()")
                    last_state = {k:live.get(k) for k in ("frameSeq","nodeCount","sceneRevision","paintedRevision")}
                    if live.get("hostErrors"):
                        raise RuntimeError(live["hostErrors"])
                    proof = (live.get("browserReports") or {}).get("spiderMonkeyProof")
                    if proof and live["nodeCount"] and live["frameSeq"]:
                        return {**proof, "startup":live["browserReports"].get("spiderMonkeyBoot"),
                                "toHostFrameMs":round((time.monotonic() - started) * 1000)}
                    return None

                try:
                    proof = until(booted, 90)
                except TimeoutError as error:
                    raise TimeoutError(f"Web Host did not reach a usable frame. Last state {last_state}") from error
                assert proof["engine"].startswith("JavaScript-C") and proof["instances"] == 8, proof
                boots.append(proof)
                epoch = cli("acquire", "--role", "controller")["lease_epoch"]
                check_engine()
                node("nav-home")
                yield
            finally:
                page.close()
        if launcher:
            assert not ready.exists(), "Shutdown did not retire the Web Preview connection file"

    @contextmanager
    def mobile_host():
        nonlocal epoch, endpoint, active_target
        epoch = None

        def ready_to_drive():
            try:
                return query("nav-home")
            except (RuntimeError, subprocess.TimeoutExpired):
                # Avoid saturating a forwarded device while the VM is starting.
                time.sleep(1)
                return None

        started_at = time.monotonic()
        with device.launch() as endpoint:
            until(ready_to_drive, args.device_ready_timeout)
            elapsed_ms = round((time.monotonic() - started_at) * 1000)
            epoch = cli("acquire", "--role", "controller")["lease_epoch"]
            check_engine()
            matrix = read_matrix(cli, "android" if device.android else "ios",
                                 destination=out / f"matrix-{len(session.starts) + 1}.json")
            active_target = matrix["activeTarget"]
            bounds = until(lambda: query("cavetto-shell"))["bounds"]
            session.started(active_target, bounds, elapsed_ms)
            session.wait_for_motion(cli, until, min(30, args.device_ready_timeout))
            args.width, args.height = bounds["width"], bounds["height"]
            if not trace and not device.empty():
                raise RuntimeError("Use a fresh test simulator. The existing library was left intact.")
            yield

    def idb_file(operation, path=None, data=None):
        return page.evaluate("""async ([library, op, path, data]) => {
          const db = await new Promise((resolve, reject) => {
            const req = indexedDB.open(library);
            req.onsuccess = () => resolve(req.result);
            req.onerror = () => reject(req.error);
          });
          try {
            const result = await new Promise((resolve, reject) => {
              const tx = db.transaction("files", op === "edit" ? "readwrite" : "readonly");
              const table = tx.objectStore("files");
              const req = op === "edit" ? table.put(new Uint8Array(data).buffer, path)
                        : op === "count" ? table.count() : table.get(path);
              tx.oncomplete = () => resolve(req.result);
              tx.onabort = () => reject(tx.error);
            });
            return op === "read" ? Array.from(new Uint8Array(result)) : result;
          } finally { db.close(); }
        }""", [library, operation, path.relative_to(storage).as_posix() if path else None, data])

    def read_file(path):
        if device:
            return device.read(path.relative_to(storage))
        if not browser:
            return path.read_bytes()
        if boots[-1]["storage"] == "IndexedDB":
            return bytes(idb_file("read", path))
        data = page.evaluate("""async ([library, folder, name]) => {
          const root = await (await navigator.storage.getDirectory()).getDirectoryHandle(library);
          const home = await root.getDirectoryHandle("home");
          const sub = await home.getDirectoryHandle(folder);
          const file = await (await sub.getFileHandle(name)).getFile();
          return Array.from(new Uint8Array(await file.arrayBuffer()));
        }""", [library, path.parent.name, path.name])
        return bytes(data)

    def edit_existing(path, content):
        if not browser:
            path.write_bytes(content)
            return
        if boots[-1]["storage"] == "IndexedDB":
            idb_file("edit", path, list(content))
            return
        page.evaluate("""async ([library, folder, name, value]) => {
          const root = await (await navigator.storage.getDirectory()).getDirectoryHandle(library);
          const home = await root.getDirectoryHandle("home");
          const sub = await home.getDirectoryHandle(folder);
          const stream = await (await sub.getFileHandle(name)).createWritable();
          await stream.write(value);
          await stream.close();
        }""", [library, path.parent.name, path.name, content.decode()])

    def interrupt_web_result():
        # The Web journal stores the destination directly in OPFS or IndexedDB.
        key = "last-save.json"
        if boots[-1]["storage"] == "IndexedDB":
            page.evaluate("""async ([library, key]) => {
              const db = await new Promise((resolve, reject) => {
                const req = indexedDB.open(library);
                req.onsuccess = () => resolve(req.result);
                req.onerror = () => reject(req.error);
              });
              try {
                await new Promise((resolve, reject) => {
                  const tx = db.transaction("state", "readwrite");
                  const table = tx.objectStore("state");
                  const req = table.get(key);
                  req.onsuccess = () => {
                    if (req.result?.result?.status !== "saved") return tx.abort();
                    table.put({...req.result, result:null}, key);
                  };
                  tx.oncomplete = resolve;
                  tx.onabort = () => reject(tx.error || Error("No confirmed save"));
                });
              } finally { db.close(); }
            }""", [library, "sandboxes/file-manager/business/" + key])
        else:
            page.evaluate("""async ([library, key]) => {
              const root = await (await navigator.storage.getDirectory()).getDirectoryHandle(library);
              const sandboxes = await root.getDirectoryHandle("sandboxes");
              const app = await sandboxes.getDirectoryHandle("file-manager");
              const business = await app.getDirectoryHandle("business");
              const handle = await business.getFileHandle(key);
              const value = JSON.parse(await (await handle.getFile()).text());
              if (value.result?.status !== "saved") throw Error("No confirmed save");
              const stream = await handle.createWritable();
              await stream.write(JSON.stringify({...value, result:null}));
              await stream.close();
            }""", [library, key])

    def no_files():
        if device:
            return device.no_files()
        if not browser:
            return not list(storage.rglob("*.txt"))
        if boots[-1]["storage"] == "IndexedDB":
            return idb_file("count") == 0
        return page.evaluate("""async library => {
          const root = await (await navigator.storage.getDirectory()).getDirectoryHandle(library);
          const dir = await root.getDirectoryHandle("home");
          for await (const [folder, sub] of dir.entries()) {
            if (!['Documents', 'Archive'].includes(folder)) continue;
            for await (const name of sub.keys()) if (name.endsWith('.txt')) return false;
          }
          return true;
        }""", library)

    host = mobile_host if device else (web_host if browser else desktop_host)
    if driver is not None:
        return driver(host=host, cli=cli, click=click, capture=capture, read_file=read_file,
                      no_files=no_files, storage=storage, snapshots=snapshots, boots=boots)
    if args.references:
        from foundation_references import invalid_selection, verify_references
        args.feed = root / "reference-test.xml"
        targets = []
        platform = "web" if browser else {"darwin":"macos", "win32":"windows"}.get(sys.platform, sys.platform)

        @contextmanager
        def checked_host():
            with host():
                targets.append(read_matrix(cli, platform,
                               destination=out / f"matrix-{len(targets) + 1}.json")["activeTarget"])
                yield

        def damage_skin():
            invalid_selection(page, library, storage, boots[-1]["storage"] if browser else None)

        references = verify_references(checked_host, args.feed, storage, click, node, query,
                                       capture, read_file, receipt, until, no_files, damage_skin,
                                       dispatch_click, native=not browser)
        assert len(targets) == 3 and all(t == targets[0] for t in targets)
        assert targets[0]["framework"] == "foundation"
        report = {"engine":"spidermonkey", "engine_checks":engine_checks, "platform":platform, "actions":trace,
                  "profile":args.profile, "browser":args.browser if browser else None,
                  "boots":boots, "active_target":targets[0], "captures":snapshots,
                  "version":browser.browser.version if browser else None,
                  "physical_present_ms":None, "cli_act_round_trip_ms":input_times,
                  "blank_captures":blank_frames, "references":references}
        (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
        print("CAVETTO_REFERENCE_PASS", json.dumps(references))
        return

    titles = [item.findtext("{*}title") for item in ET.parse(args.feed).iter()
              if item.tag.split("}")[-1] in ("entry", "item")]
    with host():
        if not device:
            platform = "web" if browser else {"darwin":"macos", "win32":"windows"}.get(sys.platform, sys.platform)
            active_target = read_matrix(cli, platform, destination=out / "matrix.json")["activeTarget"]
            assert active_target["framework"] == "foundation", active_target
        if install:
            install.confirmed(1)
            install.command("uninstall", rejected="installation busy")
        # Start at the real Home surface on every platform. Each section
        # unmounts providers so stale click targets cannot remain routable.
        node("home")
        for key in ("nav-reader", "nav-files", "nav-board"):
            bounds = node(key)["bounds"]
            assert 0 <= bounds["y"] <= args.height - bounds["height"] + 1, (key, bounds)
        capture("00-home")
        for section in ("apps", "activity", "control", "settings"):
            click("nav-" + section)
            node("workspace-" + section)
            assert not query("home") and not query("board")
            if section == "settings":
                click("theme-light")
                assert node("appearance-summary")["name"] == "Light theme"
                capture("00-settings-light")
                click("theme-dark")
                assert node("appearance-summary")["name"] == "Dark theme"
            else:
                capture("00-" + section)
        click("nav-home")
        node("home")
        click("nav-reader")
        node("reader")
        title = node("article-title")["name"]
        first_page = node("article-body")["name"]
        assert title == titles[0] and first_page
        indicator("reader")
        if args.motion or args.motion_only:
            from foundation_motion import navigation as check_motion, reader_progress
            navigation = check_motion(cli, click, query, until, capture, out)
            navigation["reader_progress"] = reader_progress(cli, click, query, until, len(titles))
            indicator("reader")
            assert node("article-title")["name"] == title
            if args.motion_only:
                report = {"engine":"spidermonkey", "engine_checks":engine_checks, "platform":"web" if browser else "desktop",
                          "browser":args.browser if browser else None, "os":sys.platform,
                          "version":browser.browser.version if browser else None, "boots":boots,
                          "active_target":active_target, "actions":trace, "captures":snapshots,
                          "physical_present_ms":None, "cli_act_round_trip_ms":input_times,
                          "blank_captures":blank_frames, "motion":navigation}
                (out / "report.json").write_text(json.dumps(report, indent=2))
                print("CAVETTO_NAVIGATION_PASS", [r["bounds"] for r in navigation["samples"]])
                return
        from foundation_pixels import reader_pixels
        text_layout = {name:node(name)["bounds"] for name in
                       ("indicator-reader", "article-title", "article-body")}
        capture("01-reader")
        ink = reader_pixels(out / "01-reader.png", text_layout,
                            check_cjk=first_page.strip() == "A local RSS document. 测试文章。")
        (out / "reader-pixels.json").write_text(json.dumps({"layout":text_layout, **ink}, indent=2) + "\n")
        if args.android_system:
            system_flow = device.verify_android_lifecycle(query, until, titles, out)
        click("article-next")
        assert node("article-title")["name"] == titles[1]
        if args.ios_system:
            system_flow = device.verify_ios_lifecycle(query, until, titles[1], out)
        click("article-prev")
        if not node("article-page")["name"].endswith("/ 1"):
            click("article-page")
            assert node("article-body")["name"] != first_page
        click("collect")
        assert node("board-title")["name"] == title
        indicator("board")
        capture("02-board")
        if not browser and not device:
            # Desktop release bundles contain a separate shell-deck VM. The
            # signed fixture also exercises the single-shell fallback when it
            # has no optional skin. Check real input after each replacement.
            click("skin-deck")
            node("aux-surface")
            node("files")
            assert node("board-title")["name"] == title
            click("nav-reader")
            node("article-title")
            assert node("board-title")["name"] == title
            click("article-next")
            assert node("article-title")["name"] == titles[1]
            assert node("board-title")["name"] == title
            capture("02-deck")
            click("article-prev")
            if install and not query("shell-deck"):
                click("skin-deck")
            else:
                assert node("skin-switch")["name"] == "Standard Shell"
                click("skin-switch")
            assert not query("aux-surface")
            assert node("article-title")["name"] == title
            click("nav-board")
            assert node("board-title")["name"] == title
            indicator("board")
        click("skin-switch")
        assert node("board-title")["name"] == title
        click("nav-reader")
        node("article-body")
        # This button is visible on first load but may be clipped by the narrower
        # provider viewport after the layout change. Check the actual sidebar.
        if args.feed == Path("apps/foundation/welcome.xml"):
            surface, button = (node(key)["bounds"] for key in ("app-surface", "collect"))
            for axis, dimension in (("x", "width"), ("y", "height")):
                assert (surface[axis] <= button[axis] and button[axis] + button[dimension]
                        <= surface[axis] + surface[dimension] + 1), (button, surface)
        capture("03-sidebar")
        click("nav-board")
        click("save-as")
        assert title in node("picker-title")["name"]
        indicator("files")
        capture("04-picker")
        click("save-cancel")
        assert no_files()
        assert node("shell-status")["name"] == "Save cancelled"
        if browser:
            # Cancelling the destination picker created no Files task.
            click("nav-activity")
            node("activity-empty")
            click("nav-home")
            click("nav-reader")
            click("nav-board")
        click("save-as")
        if args.task:
            from foundation_task import cancel_and_retry
            task_watch = cancel_and_retry(storage, page, library, click, query, until, capture, receipt, no_files,
                                          device=device)
        else:
            click("save-documents")
        saved = until(receipt)
        assert saved["status"] == "saved", saved
        assert node("shell-status")["name"] == "Saved. Open Files for the receipt."
        file = storage / saved["file"]
        assert file.parent == storage / "Documents"
        contents = read_file(file)
        assert hashlib.sha256(contents).hexdigest() == saved["sha256"]
        assert len(contents) == saved["bytes"]
        assert contents.decode().startswith(title + "\n") and first_page in contents.decode()
        capture("05-saved")
        if install:
            if browser:
                interrupt_web_result()
            else:
                from foundation_task import (
                    interrupt_native_publication, snapshot_conflict, verify_native_recovery, verify_restarted_task,
                )
                interruption = interrupt_native_publication(storage, saved, click, node, receipt, until)
            assert cli("app", "reload")["new_generation"] == "gen-2"
            click("nav-files")
            if not browser:
                verify_native_recovery(interruption, saved, click, node, receipt, until)
            assert until(receipt) == dict(saved, status="recovered")
            assert read_file(file) == contents
            capture("08-recovered")
        # Only change the test file in a private temporary desktop/browser sandbox.
        preserved = contents if device else b"existing user content"
        if not device:
            edit_existing(file, preserved)
            # In unsigned runs leave the confirmed result intact. A stale
            # success receipt must not be trusted after an external edit.
            assert cli("app", "reload")["new_generation"] == ("gen-3" if install else "gen-2")
            click("nav-files")
            assert until(receipt)["status"] == "unknown"
            assert read_file(file) == preserved
            if not install:
                capture("05-changed")
        click("nav-board")
        click("save-as")
        click("save-documents")
        conflict = until(receipt)
        assert conflict["status"] == "conflict"
        assert read_file(file) == preserved
        expected = "gen-4" if install else ("gen-2" if device else "gen-3")
        assert cli("app", "reload")["new_generation"] == expected
        assert node("skin-switch")["name"] == ("Top tabs v1" if install else "Top tabs")
        click("nav-board")
        assert node("board-title")["name"] == title
        if install and not browser:
            before_restart = snapshot_conflict(interruption, conflict)

    def save_archive():
        click("save-as")
        click("save-archive")
        copy = until(receipt)
        assert copy["status"] == "saved", copy
        assert read_file(storage / copy["file"]) == contents
        return copy

    # A release or installation change retires both links. Check their actual
    # state after each transition, including rollback to an older trusted build.
    access = None
    can_press = bool(install and not browser and args.xvfb and sys.platform.startswith("linux"))
    if install and not browser:
        from foundation_access import denied_connections, grant_in_window, refuse_remote_allow
        access = {"native_presses": [], "restored": None}
    if install:
        install.reject_change()
        install.stage(install.pack(2, fault=True))
        try:
            with host():
                raise AssertionError("A broken signed release unexpectedly became ready")
        except (AssertionError, RuntimeError) as error:
            assert "trial-boot-failure" in str(error), error
        assert install.status()["trial"]["version"] == 2
        assert install.status()["active"]["version"] == 1
        with host():
            assert install.confirmed(1)["recovery"]
            if not browser:
                native_recovery = verify_restarted_task(interruption, before_restart)
            click("nav-files")
            assert until(receipt)["status"] == "conflict"
            assert node("skin-switch")["name"] == "Top tabs v1"
            assert read_file(file) == preserved
            if access and not can_press:
                # Retain an independently verified archive when this test has
                # no private input source for re-granting after installation.
                click("nav-board")
                assert node("board-title")["name"] == title
                archive = save_archive()
        v2 = install.pack(2)
        install.stage(v2)
        with host():
            install.confirmed(2)
            assert node("skin-switch")["name"] == "Top tabs v2"
            click("nav-board")
            assert node("board-title")["name"] == ("Article unavailable" if access else title)
            if access:
                node("save-blocked")
            capture("06-updated")
            if access:
                click("nav-apps")
                access["updated"] = denied_connections(node)
        install.command("rollback")
        with host():
            status = install.confirmed(1)
            assert status["highest"]["version"] == 2
            assert node("skin-switch")["name"] == "Top tabs v1"
            assert read_file(file) == preserved
            capture("07-rolled-back")
            if access:
                click("nav-apps")
                access["rolled_back"] = denied_connections(node)
        removed = install.command("uninstall")
        assert removed["packages_removed"] == 3 and removed["data_policy"] == "retain"
        retired = install.status()
        assert retired["active"] is None
        assert retired["grant_epoch"] == status["grant_epoch"] + 1
        assert not list((install.registry / "releases").glob("*.cavetto"))
        install.stage(v2)
    with host() as process:
        if install:
            restored = install.confirmed(2)
            assert restored["grant_epoch"] == retired["grant_epoch"]
        assert node("skin-switch")["name"] == ("Top tabs v2" if install else "Top tabs")
        if access:
            click("nav-apps")
            access["reinstalled"] = denied_connections(node)
            access["rpc_denied"] = refuse_remote_allow(cli, node, query)
            capture("09-access-denied")
            if can_press:
                access["native_presses"] = grant_in_window(env, process, args, cli, node, until)
                access["restored"] = [node(f"provider-{link}-status")["name"]
                                      for link in ("collect", "save")]
                assert access["restored"] == ["Allowed", "Allowed"]
                capture("10-access-restored")
        click("nav-board")
        if access and not can_press:
            assert node("board-title")["name"] == "Article unavailable"
            node("save-blocked")
            click("nav-files")
            assert read_file(storage / archive["file"]) == contents
        else:
            assert node("board-title")["name"] == title
            archive = save_archive()
        if not device:
            storage_summary_node = until(lambda: query("storage-spaces-summary"))
            storage_payload = json.loads(storage_summary_node["value"])
            assert storage_payload["host_directory_sync_supported"] is False, storage_payload
            sync_status = node("storage-sync-status")
            assert "Unsupported" in sync_status["name"]
            if not browser:
                rpc_usage = cli("storage", "usage")
                assert rpc_usage["host_directory_sync_supported"] is False, rpc_usage
                assert rpc_usage["cavetto_home"]["file_count"] >= 2, rpc_usage
                cache_scroll = reveal_cleanup(cli, query, sync_status["bounds"]["y"])
                cleanup_btn = node("storage-cleanup-caches")
                if cleanup_btn["bounds"]["y"] + cleanup_btn["bounds"]["height"] <= args.height:
                    click("storage-cleanup-caches")
                    status = node("shell-status")["name"]
                    assert status.startswith("Cleaned ") and "Home preserved" in status, status
                    cache_cleanup = "ui"
                else:
                    cleaned = cli("storage", "cleanup", "--scope", "all_caches")
                    assert cleaned["cavetto_home_untouched"] is True, cleaned
                    cache_cleanup = "cli"
                assert read_file(file) == preserved
                assert read_file(storage / archive["file"]) == contents
            if browser or sys.platform.startswith("linux"):
                storage_rejections = verify_storage_rejections(
                    cli, read_file, preview=bool(browser), document=(file, preserved),
                    archive=(storage / archive["file"], contents),
                )
            else:
                sync_proc = subprocess.run(
                    [args.cli, "--ready-file", ready, "storage", "sync-status"],
                    text=True, capture_output=True, timeout=15, env=env,
                )
                assert sync_proc.returncode != 0, sync_proc.stdout
        click("nav-board")
        click("board-remove")
        assert not query("board-title")
        assert read_file(file) == preserved
    if install and not device and not browser:
        deleted = install.command("uninstall", "--level", "delete-app-data")
        assert deleted["data_policy"] == "delete" and deleted["app_data_deleted"] is True
        assert deleted["cavetto_home_preserved"] is True
        assert not (install.registry / "data" / install.identity / "system").exists()
        assert not (install.registry / "data" / install.identity / "sandboxes").exists()
        assert read_file(file) == preserved
        assert read_file(storage / archive["file"]) == contents
    report = {"platform":"web" if browser else "desktop", "engine_checks":engine_checks, "engine": "spidermonkey", "title": title, "receipt": saved, "actions": trace,
              "indicator_widths": indicators, "blank_captures": blank_frames, "profile": args.profile,
              "feed_sha256": hashlib.sha256(args.feed.read_bytes()).hexdigest(),
              "restarted": True, "reload": True, "cancelled": True, "conflict_preserved": True}
    report.update(captures=snapshots, cli_act_round_trip_ms=input_times, physical_present_ms=None,
                  reader_pixels=ink)
    if selected:
        report["node_selection"] = selected[0].split(",")
    if storage_rejections is not None:
        report["storage_rejections"] = storage_rejections
    if not device and not browser:
        report["cache_cleanup"] = cache_cleanup
        if cache_scroll:
            report["cache_scroll"] = cache_scroll
    if access:
        report["provider_access"] = access
        report["native_recovery"] = native_recovery
    if task_watch:
        report["task_watch"] = task_watch
    if navigation:
        report["motion"] = navigation
    if not device:
        report.update(active_target=active_target)
        report.update(os=sys.platform, display="browser" if browser else ("Xvfb" if args.xvfb else "desktop"))
    if install:
        report.update(lifecycle=install.events, restore_verified=True, grant_epoch_rotated=True,
                      save_recovery=["recovered", "unknown", "conflict"])
    if device:
        assert len(session.starts) == 2 and len(session.actions) == len(trace)
        report.update(platform=device.platform, storage="app-private", file_verified=True,
                      active_target=active_target, mobile_launches=session.starts)
        if system_flow:
            report["android_system" if device.android else "ios_system"] = system_flow
    if browser:
        report.update(browser=args.browser, version=browser.browser.version, boots=boots,
                      storage=boots[-1]["storage"], file_verified=True)
    (out / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False))
    print("CAVETTO_FOUNDATION_PASS", json.dumps(report, ensure_ascii=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--feed", type=Path, default=Path("tests/fixtures/foundation.xml"))
    motion = parser.add_mutually_exclusive_group()
    motion.add_argument("--motion", action="store_true", help="Also reverse Shell navigation at 90 ms")
    motion.add_argument("--motion-only", action="store_true", help="Only check the Shell on desktop or Web")
    parser.add_argument("--references", action="store_true",
                        help="Use controlled test feeds to check changed articles and recovery across three starts")
    parser.add_argument("--signed", action="store_true", help="Use a signed install, verify activation, failure, rollback and reinstall")
    parser.add_argument("--node-compat", action="append", metavar="APPS",
                        help="Explicit comma-separated Node targets for debug desktop or Web Preview")
    parser.add_argument("--profile", choices=["release", "debug", "dev"], default="release")
    parser.add_argument("--out", type=Path, default=Path("target/reports/foundation"))
    parser.add_argument("--task", action="store_true", help="Hold a real library lock, watch, cancel and retry a confirmed save")
    parser.add_argument("--device-ready-timeout", type=int, default=180,
                        help="Host seconds to observe the first mobile layout. Does not change the runtime deadlines.")
    parser.add_argument("--ios-system", action="store_true", help="Check an app switch on a fresh iOS test simulator")
    parser.add_argument("--android-system", action="store_true", help="Also tap, background, resume and rotate a fresh phone AVD")
    target = parser.add_mutually_exclusive_group()
    target.add_argument("--android-serial", help="Fresh test AVD with the debug APK installed")
    target.add_argument("--ios-udid", help="Fresh iOS Simulator with the debug app installed")
    target.add_argument("--web-bridge", help="Run the same browser flow and inspect OPFS")
    parser.add_argument("--browser", choices=["chromium", "webkit", "firefox"], default="chromium")
    parser.add_argument("--host", default="target/debug/cavetto-dev-host")
    parser.add_argument("--cli", default="target/debug/cavetto-dev")
    parser.add_argument("--width", type=int, default=880)
    parser.add_argument("--height", type=int, default=680)
    parser.add_argument("--xvfb", action=argparse.BooleanOptionalAction, default=sys.platform.startswith("linux"))
    args = parser.parse_args()
    if sys.platform == "win32":
        args.host = shutil.which(args.host) or args.host
        args.cli = shutil.which(args.cli) or args.cli
    if args.node_compat:
        names = args.node_compat[0].split(",")
        if len(args.node_compat) != 1 or len(set(names)) != len(names) or any(
                not re.fullmatch(r"[a-zA-Z0-9_-]+", name) for name in names):
            parser.error("--node-compat requires one explicit list of distinct application names")
        if args.signed or args.android_serial or args.ios_udid or args.profile != "debug":
            parser.error("--node-compat requires debug desktop or Web Preview without --signed")
    if args.references and (args.task or args.signed or args.motion or args.motion_only
                            or args.android_serial or args.ios_udid):
        parser.error("--references is a separate desktop or browser test")
    if args.task and args.motion_only:
        parser.error("--task requires a full run")
    if args.motion_only and (args.signed or args.ios_udid or args.android_serial):
        parser.error("--motion-only requires an unsigned desktop or browser test")
    if args.ios_system and not args.ios_udid:
        parser.error("--ios-system requires --ios-udid")
    if args.android_system and not args.android_serial:
        parser.error("--android-system requires --android-serial")
    if args.signed and (args.android_serial or args.ios_udid or args.profile != "release"):
        parser.error("--signed uses a desktop or Web Host and release sources")
    if args.android_serial or args.ios_udid:
        args.profile = "debug"
        args.feed = Path(os.environ.get("CAVETTO_DEV_FEED_XML", "apps/foundation/welcome.xml"))
        args.xvfb = False
    with tempfile.TemporaryDirectory(prefix="cavetto-foundation-") as tmp:
        if args.web_bridge:
            from playwright.sync_api import sync_playwright
            with sync_playwright() as playwright:
                options = {}
                if args.browser == "chromium":
                    options.update(executable_path=shutil.which("chromium"))
                browser = playwright[args.browser].launch(**options)
                try:
                    verify(args, dict(os.environ), Path(tmp), browser.new_context(viewport={"width": args.width, "height": args.height}))
                finally:
                    browser.close()
        elif args.xvfb:
            with running(["Xvfb", "-displayfd", "1", "-screen", "0", f"{args.width}x{args.height}x24",
                          "-nolisten", "tcp"], stdout=subprocess.PIPE, text=True) as server:
                number = server.stdout.readline().strip()
                if not number.isdigit() or server.poll() is not None:
                    raise RuntimeError("Could not start a private Xvfb display")
                env = dict(os.environ, DISPLAY=":" + number, XDG_RUNTIME_DIR=tmp, XDG_SESSION_TYPE="x11")
                env.pop("WAYLAND_DISPLAY", None)
                verify(args, env, Path(tmp))
        else:
            verify(args, dict(os.environ), Path(tmp))
