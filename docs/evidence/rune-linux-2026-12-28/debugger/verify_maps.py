"""Check the archived project mapping, independent watchers and debugger observations."""

import hashlib
import json
from pathlib import Path


HERE = Path(__file__).resolve().parent
PINS = {
    "maps.json": "4dc0b8a3e308cc4babd85726545faab5a7ff561b5325c2685612dcc28871055e",
    "maps-hosts.json": "7d16a70b4c974465f2ef1b07769ec9538ae9e9b3b6dad62047ea6526fc18d52b",
}


def check(condition, message):
    if not condition:
        raise ValueError(message)


def digest(name):
    return hashlib.sha256((HERE / name).read_bytes()).hexdigest()


def verify_project(report):
    events = report["events"]
    engine = events[-1]["engine"]
    check(events[-1]["event"] == "maps-passed" and engine.startswith("JavaScript-C"), "completion")
    check({x["target"] for x in events} == {"native", "web"}, "paired hosts")
    builds = []
    for target in ("native", "web"):
        stream = [e for e in events if e["target"] == target]

        def select(kind):
            return [e for e in stream if e["event"] == kind]

        order = [x["event"] for x in stream if x["event"] not in {"source", "created", "maps-passed"}]
        cycle = ["map-checked", "map-loaded", "map-checked"]
        check(order == ["started", "edition", *cycle, "edition", "reloaded", *cycle,
                        "map-refused", "map-checked", "map-refused", "map-checked",
                        "session-input", "map-checked", "saved", "closed"], "event order")
        a, b = select("edition")
        builds.append([{k: v for k, v in e.items() if k != "target"} for e in (a, b)])
        check((a["edition"], b["edition"], a["line"], b["line"]) == ("A", "B", 33, 66), "edit")
        check(a["config_sha256"] == b["config_sha256"] and all(
            a[k] != b[k] for k in ("source_sha256", "map_sha256", "bundle_sha256")), "artifacts")
        for i, (version, boot, loaded) in enumerate(zip(
                (a, b), select("started") + select("reloaded"), select("map-loaded"), strict=True), 1):
            proof = boot if target == "native" else boot["proof"]
            check(boot["generation"] == i and boot["backend"] == "rune" and proof["engine"] == engine,
                  "generation or engine")
            check(version["revision"] == loaded["revision"] == "rev-" + version["bundle_sha256"][:12]
                  and type(loaded["mapped_lines"]) is int and loaded["mapped_lines"] > 0, "active map")
        if target == "web":
            check(select("reloaded")[0]["worker_replaced"] is True, "worker reload")
        checks = select("map-checked")
        check([x["stage"] for x in checks] == ["automatic", "loaded"] * 2 +
              ["after-stale", "after-observer", "after-save"], "checks")
        for index, row in enumerate(checks):
            version = a if index < 2 else b
            check((row["line"], row["revision"], row["old_line"], row["depth"]) ==
                  (version["line"], version["revision"], None if index < 2 else a["line"], 2), "owner")
        check([(r["edition"], r["code"]) for r in select("map-refused")] ==
              [("A", "STALE_SOURCE_MAP"), ("B", "PERMISSION_DENIED")], "refusals")
        edit, = select("session-input")
        saved, = select("saved")
        check(edit["same_host"] is True and edit["value"] == target + " edition b"
              and saved["revision"] == b["revision"]
              and saved["screenshot_sha256"] == digest("maps-" + target + ".png"), "saved B")
    check(builds[0] == builds[1], "different project inputs")


def verify_hosts(project, extra):
    run = extra["debugger"]
    for key in ("inputs", "frames", "scope", "before", "after", "changed_pixels", "exit"):
        for earlier in json.loads((HERE / "summary.json").read_text()):
            check(run[key] == earlier[key], "debugger " + key)
    for name in ("cavetto-dev", "cavetto-dev-host"):
        check(run["inputs"][name] == project["versions"]["bin/" + name], name)
    for frame in ("before.png", "after.png"):
        check(digest(frame) == run["frames"][frame], frame)
    check(run["exit"] == 0 and run["old_generation"] != run["new_generation"], "debugger reload")
    check(len(set(extra["runtime_tests"])) == 15, "Rust results")
    revisions = set()
    for name, line, outcomes in (("Alpha", 34, ["idle", "build_failed", "reload_failed", "reloaded"]),
                                 ("Beta", 37, ["idle", "idle", "build_failed", "reloaded"])):
        events = extra["watch"][name]
        old, new = [r["revision"] for r in events if r["event"] in {"initial", "repaired"}]
        revisions.update((old, new))
        monitor = [r for r in events if r["event"] == "project-watch"]
        check([r["outcome"] for r in monitor] == outcomes and all(r["connected"] is True for r in monitor),
              name + " watch")
        check([r["active_code_revision"] for r in monitor] == [old, old, old, new], name + " retention")
        check([(r["revision"], r["line"], r["id"], r["reverse"]) for r in events if r["event"] == "source"]
              == [(rev, line, "save-note", True) for rev in (old, new)], name + " locations")
        check([(r["stage"], r["revision"], r["line"]) for r in events if r["event"] == "rejected"]
              == [(v.removesuffix("_failed"), old, line) for v in outcomes if v.endswith("_failed")],
              name + " failures")
    check(len(revisions) == 4 and extra["watch"]["Alpha"][-1]["foreign_cursor"] == "WATCH_STALE_CURSOR",
          "watch isolation")


if __name__ == "__main__":
    for path, pin in PINS.items():
        check(digest(path) == pin, path)
    paired = json.loads((HERE / "maps.json").read_text())
    verify_project(paired)
    verify_hosts(paired, json.loads((HERE / "maps-hosts.json").read_text()))
    print("14 map checks, 4 refusals, 2 saved images, 2 project watchers and Linux reattachment verified")
