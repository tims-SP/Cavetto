"""Supplemental single-process ownership & history probe. Not a v1 remount gate."""

import sys, subprocess as sp, tempfile, importlib, time, json, os, re
from pathlib import Path

sys.path.insert(0, "tools/e2e")
from project_x11 import desktop, X11
from browser_metrics import process_tree_rss_kib
from dev_credentials import control_env
from uikit_remount import BOX, check_graph, check_initial_motion

s = importlib.import_module("run-uikit-cli-suite")
cli = "target/release/cavetto-dev"
out = Path(sys.argv[1])
out.mkdir(parents=True)
count = int(sys.argv[2])


def rpc(*args):
    return s.run_cli(cli, ready, *args)["data"]


def press(name):
    s.wait_bounds(cli, ready, name)
    event = rpc("act", name, "--action", "click")["outcome"]
    assert event["route"] == "host_input" and event["routedPublicId"] == name and event["listenerInvoked"]


def archive(view):
    global last
    trace = rpc("motion", "trace", "1024" if not last else "256")
    stats = trace["stats"]
    high = stats["total_emitted"]
    assert high > last and stats["capacity"] == 4096
    assert stats["dropped_events"] == view["trace_dropped_events"] == max(0, high - stats["capacity"])
    delta = [t for t in trace["events"] if t["seq"] > last]
    assert [t["seq"] for t in delta] == list(range(last + 1, high + 1))
    last = high
    with (out / "events.jsonl").open("a") as log:
        for event in delta:
            log.write(json.dumps(event) + "\n")
    return stats


with tempfile.TemporaryDirectory() as d, desktop(Path(d), control_env()) as env:
    ready = Path(env["XDG_RUNTIME_DIR"]) / "session.json"
    log = Path(d) / "log"
    with log.open("w") as f:
        p = sp.Popen(
            [
                "heaptrack", "-o", str(out / "profile"), "target/release/cavetto-dev-host",
                "--bundle",
                "dist/uikit-showcase.debug.js",
                "--framework",
                "uikit",
                "--listen",
                "127.0.0.1:0",
                "--width",
                "1280",
                "--height",
                "800",
                "--data-dir",
                d + "/data",
                "--ready-file",
                ready,
            ],
            env=dict(env, RUNE_CPU_FIRST="only", VK_DRIVER_FILES="/dev/null"),
            stdout=f,
            stderr=sp.STDOUT,
        )
        try:
            deadline=time.monotonic()+60
            while True:
                children=Path(f"/proc/{p.pid}/task/{p.pid}/children").read_text().split()
                hosts=[int(ch) for ch in children if Path(f"/proc/{ch}/exe").resolve().name=="cavetto-dev-host"]
                if len(hosts)==1:
                    pid=hosts[0]
                    break
                if p.poll() is not None or time.monotonic()>deadline:raise RuntimeError("no host child")
                time.sleep(.05)
            class ProfiledHost:
                def __init__(self,pid):
                    self.pid=pid
                def poll(self):
                    return p.poll()
            s.await_descriptor(ProfiledHost(pid), log, "CAVETTO_DEV_HOST_READY:", ready)
            window = X11(env, pid)
            s.wait_bounds(cli, ready, "uikit-showcase-root")
            rpc("acquire", "--role", "controller")
            rpc("clock", "mode", "deterministic_test")
            check_initial_motion(rpc("clock", "advance", "2100")["snapshot"])
            owners = set()
            last = 0
            for i in range(count):
                press("tab-motion-btn")
                rpc("clock", "advance", "1500")
                node = s.wait_bounds(cli, ready, BOX)
                owner = int(re.fullmatch(r"scene:(\d+):rev:\d+", node["instanceId"])[1])
                assert owner not in owners
                owners.add(owner)
                check_graph(rpc("motion", "graph")["graph"], True)
                press("showcase-animated-toggle-btn")
                rpc("clock", "advance", "1500")
                press("showcase-shared-toggle-btn")
                active = rpc("clock", "advance", "60")["snapshot"]
                assert (
                    active["clock_mode"] == "deterministic_test"
                    and len(active["sessions"]) == 1
                    and active["sessions"][0]["status"] == "active"
                )
                press("tab-overlays-btn")
                s.wait_bounds(cli, ready, "showcase-overlays-panel")
                check_graph(rpc("motion", "graph")["graph"], False)
                gone = rpc("motion", "snapshot")
                view = gone["snapshot"]
                assert (
                    not view["active_track_count"]
                    and not view["tracks"]
                    and not view["resolved_values"]
                    and not gone["presentation"]["proxies"]
                )
                assert len(view["sessions"]) == 1 and view["sessions"][0]["status"] == "evicted"
                assert rpc("source", "--id", BOX)["reason"] == "NODE_NOT_FOUND"
                stats = archive(view)
                row = dict(round=i + 1, owner=owner, rssKiB=process_tree_rss_kib(pid), trace=stats)
                print(json.dumps(row), flush=True)
                with (out / "measurements.jsonl").open("a") as measurements:
                    measurements.write(json.dumps(row) + "\n")
            window.close()
            assert p.wait(timeout=120) == 0
        finally:
            if p.poll() is None:
                if "pid" in locals() and Path(f"/proc/{pid}/exe").resolve().name=="cavetto-dev-host":
                    os.kill(pid,15)
                else:
                    p.terminate()
                p.wait(timeout=30)
