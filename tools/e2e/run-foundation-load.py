#!/usr/bin/env python3
"""K14 Linux Foundation workload. Run from the repo root with a local RSS/Atom feed.

python3 tools/e2e/run-foundation-load.py --feed rust-blog.xml --out target/reports/load
Requires prebuilt SpiderMonkey Host, Dev CLI, release bundles, Xvfb, libXtst and Pillow.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import ctypes
import errno
import hashlib
import importlib
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time
import xml.etree.ElementTree as ET

from core_matrix import read_matrix
from foundation_pixels import reader_pixels

foundation = importlib.import_module("run-foundation-cli")
LIMIT = 2 * 1024 * 1024
NEXT = ("act", "article-next", "--action", "click")
RELOAD = ("app", "reload")


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def workload(source, path):
    """Cycle real article bodies up to the Reader's 64 item / 2 MiB caps."""
    require(source.stat().st_size <= LIMIT, "source exceeds 2 MiB")
    raw = source.read_bytes()
    articles = []
    for entry in ET.fromstring(raw).iter():
        if entry.tag.split("}")[-1] not in ("entry", "item"):
            continue
        title = (entry.findtext("{*}title") or "").strip()
        link = entry.find("{*}link")
        url = (link.get("href") or link.text) if link is not None else ""
        text = next(("".join(node.itertext()) for tag in ("content", "encoded", "description", "summary")
                     if (node := entry.find("{*}" + tag)) is not None), "")
        if title and text.strip():
            articles.append((title, url, text))
    require(len(articles) >= 2 and articles[0][0] != articles[1][0], "need distinct first two articles")
    prefix = b'<rss version="2.0"><channel><title>Reader load</title>'
    suffix = b'</channel></rss>'
    items = []
    size = len(prefix) + len(suffix)
    for i in range(64):
        title, url, content = articles[i % len(articles)]
        item = ET.Element("item")
        ET.SubElement(item, "title").text = title
        ET.SubElement(item, "link").text = url
        ET.SubElement(item, "description").text = content
        data = ET.tostring(item, encoding="utf-8")
        if size + len(data) > LIMIT:
            break
        size += len(data)
        items.append(data)
    require(len(items) >= 2 and size >= 512 * 1024, "need at least 512 KiB of article data within caps")
    feed = prefix + b"".join(items) + suffix
    path.write_bytes(feed)
    return [articles[0][0], articles[1][0]], {
        "source_sha256": digest(raw), "source_items": len(articles), "rss_bytes": len(feed),
        "rss_items": len(items), "rss_sha256": digest(feed), "expansion": "cycle original entries",
    }


@contextmanager
def delayed_preferences(path, reload_call):
    """Pause only the candidate's private preference read in Workspace::start."""
    os.mkfifo(path, 0o600)
    try:
        def connect():
            try:
                return os.open(path, os.O_WRONLY | os.O_NONBLOCK)
            except OSError as error:
                if error.errno != errno.ENXIO:
                    raise
        with ThreadPoolExecutor(1) as worker:
            future = worker.submit(reload_call)
            fd = foundation.until(connect, 12)
            try:
                yield future
            finally:
                os.close(fd)  # EOF releases the candidate, using default preferences.
    finally:
        path.unlink(missing_ok=True)


def native_click(display_name, bounds):
    """Send to our Xvfb only. An overlapping CLI RPC can start after the reload."""
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x11.XOpenDisplay(display_name.encode()))
    require(display.value, "cannot open test X display")
    x = round(bounds["x"] + bounds["width"] / 2)
    y = round(bounds["y"] + bounds["height"] / 2)
    try:
        require(xtest.XTestFakeMotionEvent(display, 0, x, y, 0), "XTest motion failed")
        require(xtest.XTestFakeButtonEvent(display, 1, 1, 0), "XTest button press failed")
        require(xtest.XTestFakeButtonEvent(display, 1, 0, 0), "XTest button release failed")
        x11.XSync(display, 0)
    finally:
        x11.XCloseDisplay(display)


def verify(args, env, root, report):
    rss = root / "load.xml"
    titles, report["input"] = workload(args.feed, rss)
    # Keep all reloads on the same bytes, even if a build updates dist.
    for name in ("shell", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video"):
        for suffix in (".js", ".js.manifest.json"):
            filename = name + suffix
            raw = Path("dist", filename).read_bytes()
            (root / filename).write_bytes(raw)
            report["sha256"][filename] = digest(raw)
    ready = root / "ready.json"
    skin = root / "system" / "presentation" / "shell.json"
    cmd = [args.host, "--feed", rss, "--framework", "foundation", "--profile", "release",
           "--bundle", root / "shell.js", "--listen", "127.0.0.1:0", "--ready-file", ready,
           "--data-dir", root, "--width", "880", "--height", "680"]
    epoch = None
    started = time.monotonic()

    def elapsed():
        return round(1000 * (time.monotonic() - started), 2)

    phase = "startup"

    def cli(*command, lease=None, reject=None):
        use_epoch = epoch if lease is None else lease
        options = ["--lease-epoch", str(use_epoch)] if use_epoch is not None else []
        begin = elapsed()
        result = subprocess.run([args.cli, "--ready-file", ready, *options, *command],
                                env=env, timeout=45, capture_output=True, text=True)
        sample = {"phase": phase, "command": command[0], "start_ms": begin,
                  "cli_ms": round(elapsed() - begin, 2), "exit": result.returncode}
        if command[0] == "act":
            sample["action"] = command[1]
        report["calls"].append(sample)
        require(result.stdout, f"CLI {command[0]} exited {result.returncode} without JSON")
        response = json.loads(result.stdout)
        if not response["ok"]:
            error = response["error"]
            sample["error"] = error["code"]
            # Record only known diagnostic text. Never retain the ready descriptor, endpoint,
            # credentials, session dump, stderr or arbitrary Host errors.
            for reason in ("timed out waiting for current layout", "JS dispatch timeout",
                           "Rune window dispatch timeout", "stale input generation",
                           "fenced controller lease epoch", "hot reload timed out before commit"):
                if reason in error["message"]:
                    sample["reason"] = reason
            require(reject and result.returncode == 2 and reject == (sample["error"], sample.get("reason")),
                    f"unexpected rejection {sample}")
            return
        require(result.returncode == 0 and not reject, f"expected {reject}, got success {sample}")
        data = response["data"]
        if command[0] == "act":
            outcome = data["outcome"]
            sample.update(revision=outcome["sceneRevision"], sequence=outcome["sequence"],
                          frame=outcome["frameId"])
            require(outcome["routedPublicId"] == command[1] and outcome["route"] == "host_input"
                    and outcome["listenerInvoked"] and outcome["frameworkFlushed"]
                    and outcome["sceneCommitted"], "missing committed Host input")
        elif command == RELOAD:
            sample.update(old=data["old_generation"], new=data["new_generation"])
        return data

    def node(name, revision=None):
        def painted():
            data = cli("query", "--id", name)
            if data["boundsConsistent"] and len(data["matches"]) == 1:
                require(data["renderedSceneRevision"] == data["sceneRevision"] and
                        (revision is None or revision == data["sceneRevision"]), "incoherent scene")
                return data["matches"][0]
        return foundation.until(painted, 45)

    def open_reader():
        node("home")
        node("nav-reader")
        result = cli("act", "nav-reader", "--action", "click")["outcome"]
        require(result["routedPublicId"] == "nav-reader" and result["route"] == "host_input"
                and result["listenerInvoked"] and result["sceneCommitted"], "Reader launcher failed")
        check_reader(0, result["sceneRevision"])

    def check_reader(index, revision=None):
        require(node("article-title", revision)["name"] == titles[index], "unexpected Reader title")

    def checkpoint(label, expected):
        data = cli("status")
        generation = data["app"]["generation_id"]
        status = Path(f"/proc/{host.pid}/status").read_text().splitlines()
        memory = {k: int(v.split()[0]) for k, v in (line.split(":", 1) for line in status)
                  if k in ("VmRSS", "VmHWM")}
        report["samples"].append({"label": label, "generation": generation, "at_ms": elapsed(),
                                  "linux_proc_kib": memory, "telemetry": data["telemetry"]})
        require(generation == f"gen-{expected}", "unexpected session generation")
        require(data["telemetry"]["t4_gpu_present_latency_ms"] is None, "unexpected hardware timing")

    def click(index, generation):
        action = "article-next" if index else "article-prev"
        data = cli("act", action, "--action", "click")
        check_reader(index, data["outcome"]["sceneRevision"])
        checkpoint(action, generation)

    def capture(name, generation):
        marker = "indicator-reader"
        foundation.until(lambda: abs(node(marker)["bounds"]["width"] - 34) <= 1)
        bounds = {key: node(key)["bounds"] for key in (marker, "article-title", "article-body")}
        path = root / (name + ".png")

        def visible():
            artifact = cli("capture", "--out", str(path))["artifact"]
            raw = path.read_bytes()
            sha = digest(raw)
            require(artifact["sha256"] == sha and artifact["generation_id"] == f"gen-{generation}",
                    "unexpected capture provenance")
            # The layout callback can precede the first X11 swap.
            if len(raw) < 2000:
                key = name + "_blank_readbacks"
                if key not in report:
                    (args.out / ("blank-" + path.name)).write_bytes(raw)
                report[key] = report.get(key, 0) + 1
                return False
            (args.out / path.name).write_bytes(raw)
            report[name] = {"sha256": sha, "generation": generation, "ink": reader_pixels(path, bounds)}
            return True
        foundation.until(visible, 45)

    def advanced(data):
        require(data["old_generation"] == f"gen-{generation}" and
                data["new_generation"] == f"gen-{generation + 1}", "reload skipped a generation")
        open_reader()
        checkpoint("committed", generation + 1)
        return generation + 1

    log = root / "host.log"
    with log.open("wb") as stream, foundation.running(
            cmd, env=env, stdout=subprocess.DEVNULL, stderr=stream) as host:
        foundation.until(lambda: ready.exists() or host.poll() is not None, 45)
        require(ready.exists(), "Host startup failed")
        epoch = cli("acquire", "--role", "controller")["lease_epoch"]
        target = read_matrix(cli, "linux")["activeTarget"]
        require(target["framework"] == "foundation" and target["buildProfile"] == "release",
                "unexpected Foundation target")
        report["target"] = {k: target[k] for k in ("os", "arch", "engine", "framework", "buildProfile")}
        generation = 1
        open_reader()
        position = f"1 / {report['input']['rss_items']}"
        page = cli("query", "--text", position, "--allow-ambiguous")
        require(page["boundsConsistent"] and any(m["name"] == position for m in page["matches"]),
                "Reader did not load the expected number of items")
        report["input"]["displayed_position"] = position
        checkpoint("startup", generation)
        capture("initial", generation)
        phase = "ordinary"
        for _ in range(args.rounds):
            for index in (1, 0, 1, 0):
                click(index, generation)
            generation = advanced(cli(*RELOAD))
            previous = epoch
            epoch = cli("acquire", "--role", "controller")["lease_epoch"]
            require(epoch > previous, "controller epoch did not advance")
            cli(*NEXT, lease=previous, reject=("PERMISSION_DENIED", "fenced controller lease epoch"))
            check_reader(0)

        # Queue a real Rune click in the old workspace as its replacement stages.
        phase = "overlap"
        bounds = node("article-next")["bounds"]
        with delayed_preferences(skin, lambda: cli(*RELOAD)) as reload_request:
            report["old_input"] = {"source": "XTest", "target": "article-next",
                                   "generation": generation, "at_ms": elapsed()}
            native_click(env["DISPLAY"], bounds)
            time.sleep(0.5)
            require(not reload_request.done(), "reload did not wait for queued input")
        generation = advanced(reload_request.result())
        rejection = "Cavetto input failed: stale input generation"
        require(rejection.encode() in log.read_bytes(), "no stale generation rejection")
        report["old_input"]["rejection"] = rejection
        click(1, generation)
        # Hold until the Host itself rejects pre-commit. The late candidate must
        # be discarded before the following click can run on the old worker.
        phase = "injected_precommit_timeout"
        with delayed_preferences(skin, lambda: cli(*RELOAD, reject=(
                "HOST_ERROR", "hot reload timed out before commit"))) as expired:
            expired.result()
        check_reader(1)
        phase = "recovery"
        click(0, generation)
        generation = advanced(cli(*RELOAD))
        click(1, generation)
        capture("recovered", generation)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, default=Path("target/debug/cavetto-dev-host"))
    parser.add_argument("--cli", type=Path, default=Path("target/debug/cavetto-dev"))
    parser.add_argument("--feed", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, choices=range(2, 11), default=3)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    report = {"passed": False, "rounds": args.rounds, "calls": [], "samples": [],
              "t4_gpu_present_latency_ms": None, "physical_present_ms": None,
              "timing": "CLI subprocess wall time. Host telemetry is sampled after coherent layout."}
    try:
        report["sha256"] = {}
        for path in (args.host, args.cli):
            with path.open("rb") as source:
                report["sha256"][path.name] = hashlib.file_digest(source, "sha256").hexdigest()
        with tempfile.TemporaryDirectory() as folder, foundation.running(
                ["Xvfb", "-displayfd", "1", "-screen", "0", "880x680x24", "-nolisten", "tcp"],
                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True) as server:
            display = server.stdout.readline().strip()
            require(display.isdigit(), "Xvfb startup failed")
            env = {k: v for k, v in os.environ.items() if not k.startswith(("CAVETTO_", "XDG_"))}
            env.update(DISPLAY=":" + display, HOME=folder, XDG_RUNTIME_DIR=folder, TMPDIR=folder)
            env.pop("WAYLAND_DISPLAY", None)
            verify(args, env, Path(folder), report)
        clicks = [call["cli_ms"] for call in report["calls"]
                  if call["command"] == "act" and not call["exit"]]
        report["cli_click_ms"] = {"count": len(clicks), "median": statistics.median(clicks),
                                  "max": max(clicks)}
        report["passed"] = True
    except BaseException as error:
        report["failure"] = {"type": type(error).__name__}
        if isinstance(error, (RuntimeError, ValueError)) and not isinstance(error, json.JSONDecodeError):
            report["failure"]["message"] = str(error)
        raise
    finally:
        report["calls"].sort(key=lambda sample: sample["start_ms"])
        (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print("CAVETTO_FOUNDATION_LOAD_PASS", args.out)


if __name__ == "__main__":
    main()
