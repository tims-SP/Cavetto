"""Verify one isolated Worker script failure and its in-page retry offline."""
import argparse
import copy
import importlib.util
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("restart", HERE / "restart.py")
restart = importlib.util.module_from_spec(spec)
spec.loader.exec_module(restart)
p, sha, check = restart.paired, restart.sha, restart.check
SNAPSHOT = "4c87cdb0b61ba1bb757b2b55d32f921397d4aa95df8156c47da108df45ed67e9"
WORKER = "platforms/web/cavetto-spidermonkey-worker.js"
MAIN = ("platforms/web/cavetto-web-runtime.js", "platforms/web/cavetto-spidermonkey.js", "bridge/source",
        "pkg/cavetto_rune_web_host_bg.wasm", "pkg/cavetto_spidermonkey.wasm")


def original(root, data, local):
    files = []
    last = None
    for i, driver in enumerate(("worker-live.py", "timed.py"), 1):
        folder = root / f"local{i}"
        raw, obs = folder / "report.json", folder / "worker-live.json"
        report, row = (json.loads(path.read_bytes()) for path in (raw, obs))
        check((root / f"local{i}.status").read_text().strip() == str(2 - i)
              and row["driver"] == sha(root / driver), "run or driver")
        check(row["originalArchives"] == data["archives"] and row["changed"] == {restart.HTML: local["html"]}
              and row["revision"] == data["revision"] and report["scripts"] == data["scripts"]
              and report["inputs"] == restart.trial_inputs(data, local["html"])
              and row["browser"] == report["browser"] == data["browser"]
              and row["before"] == row["afterFiles"] == local["samples"][0]["inputs"], "source")
        check({k: sha(folder / (k + ".png")) for k in row["screenshots"]} == row["screenshots"], "screens")
        files.append(dict(observation=sha(obs), driver=row["driver"]))
        cut = row["failedBoot"]["split"]
        common = dict(report=sha(raw), blocked=row["blocked"], first=sorted(row["resources"][:cut]),
                      retry=sorted(row["resources"][cut:]), failed=row["failedBoot"],
                      addressUnchanged=row["sameAddress"], failurePng=row["screenshots"]["01-worker"],
                      consoleErrors=row["consoleErrors"], pageErrors=row["pageErrors"],
                      external=row["unexpectedOrigins"])
        if i == 1:
            check(not row.get("complete") and row["failure"]["type"] == "TypeError"
                  and row["failure"]["stage"] == "first slider through host_input", "first attempt")
            last = common
        else:
            check(row["complete"] is True and row["bridgeExit"] == 0 and common == last, "reproduction")
    action = row["action"].copy()
    frame, receipt = action.pop("frameId"), action.pop("frameReceipt")
    check(frame == f'web-frame-{action["afterHostFrame"]}' and receipt == {
        "status": "complete", "frame_id": frame, "scene_revision": action["sceneRevision"]}, "frame receipt")
    return dict(**common, files=files, inputs=row["before"]["inputDigest"], ready=row["recovered"],
                action=dict(action, receipt=receipt["status"]), after=row["after"],
                hud=row["hud"], pixels=row["pixels"])


def replay(w, data, local):
    inputs = restart.trial_inputs(data, local["html"])
    check(data["revision"] == local["baseRevision"] == p.REVISION and data["browser"] == local["browser"]
          and len(inputs) == 37 and w["inputs"] == p.digest(inputs) == local["samples"][0]["inputs"]["inputDigest"],
          "HTML and package")
    left, right = w["files"]
    check(all(left[k] != right[k] for k in ("driver", "observation")), "separate observations")
    good = [[name, 200] for name in MAIN]
    check(w["blocked"] == [dict(path=WORKER, method="GET", type="script")]
          and w["first"] == sorted(good + [[WORKER, "failed"]])
          and w["retry"] == sorted(good + [[WORKER, 200], ["platforms/web/cavetto-wasi.js", 200]]), "script only")
    check(len(w["addressUnchanged"]) == 2 and all(x is True for x in w["addressUnchanged"])
          and w["pageErrors"] == w["external"] == 0 and w["consoleErrors"] == 1, "navigation")
    f = w["failed"]
    check(all(f[k] is True for k in ("startupTitle", "workerHint", "retryVisible", "hudInert"))
          and all(f[k] is False for k in ("hudVisible", "workerBooted", "interactive", "contentFrame"))
          and all(f[k] == 0 for k in ("nodeCount", "revision", "frame", "visibleWorkers", "createdWorkerEvents"))
          and f["split"] == f["responseCount"] == len(w["first"]) and f["errors"] == 1
          and f["errorSources"] == ["startup"] and f["errorMatches"] == [True], "failed boot")
    a, b, act, hud = (w[k] for k in ("ready", "after", "action", "hud"))
    for state in (a, b):
        check(state["backend"] == "rune" and state["renderer"] == "cpu" and state["workerBooted"] is True
              and state["workers"] == state["generation"] == 1 and state["hudInert"] is False
              and state["overlayHidden"] is True and p.positive(state["nodeCount"]), "worker")
    check(a["newPage"] is a["sameLedger"] is True and a["instances"] == a["workerEvents"] == 1
          and p.ms(a["firstFrameMs"]) and p.ms(a["firstInteractiveMs"])
          and 0 < a["firstFrameMs"] <= a["firstInteractiveMs"] and 0 < a["firstContentFrame"] <= a["frame"], "retry")
    check(act["route"] == "host_input" and act["eventDispatched"] is act["listenerInvoked"] is True
          and act["routedPublicId"] == act["target"] == p.TARGETS[0] and act["receipt"] == "complete"
          and act["frameChanged"] is True and (act["beforeValue"], act["afterValue"]) == (65, 70)
          and a["revision"] == act["beforeRevision"] == 1 and b["revision"] == act["sceneRevision"] == 2, "slider")
    t = act["browserTiming"]
    check(t["pageFrameOffset"] == 0 and t["generation"] == 1
          and a["frame"] <= act["beforeHostFrame"] < t["firstDrawnFrame"] <= t["acknowledgedPageFrame"]
          <= t["returnedPageFrame"] == act["afterHostFrame"] <= b["frame"], "draw")
    dispatch, call, paint, elapsed = (t[k] for k in p.TIMES)
    check(all(map(p.ms, [dispatch, call, paint, elapsed, act["cliMs"]])) and call <= dispatch
          and call + paint <= elapsed + 0.002, "timing")
    check(hud["opened"] is hud["closedByEscape"] is True and hud["revision"] == b["revision"]
          and hud["pageFrame"] >= b["frame"] and w["pixels"]["changedLumaPixels"] > 0, "live HUD")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--reports", type=Path)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    check(all(sha(HERE / name) == expected for name, expected in (
        ("worker.json", SNAPSHOT), ("summary.json", p.SNAPSHOT), ("local.json", restart.LOCAL))), "snapshot SHA-256")
    w, data, local = (json.loads((HERE / (name + ".json")).read_bytes()) for name in ("worker", "summary", "local"))
    replay(w, data, local)
    if args.reports:
        check(original(args.reports, data, local) == w, "raw observations")
    if args.self_test:
        for section, key, value, why in (
            ("files", 1, w["files"][0], "separate observations"), ("addressUnchanged", 1, False, "navigation"),
            ("failed", "workerHint", False, "failed boot"), ("failed", "hudInert", False, "failed boot"),
            ("first", 0, ["bridge/source", "failed"], "script only"), ("ready", "newPage", False, "retry"),
            ("ready", "workers", 2, "worker"), ("action", "listenerInvoked", False, "slider"),
            ("ready", "sameLedger", False, "retry"), ("action", "receipt", "pending", "slider"),
            ("action", "afterHostFrame", w["action"]["beforeHostFrame"], "draw"), ("hud", "opened", False, "live HUD")
        ):
            bad = copy.deepcopy(w)
            bad[section][key] = value
            try:
                replay(bad, data, local)
            except ValueError as exc:
                check(str(exc) == why, "unexpected rejection")
            else:
                raise ValueError("accepted " + why)
    print("Worker script interruption, retry, slider frame and live HUD verified")


if __name__ == "__main__":
    main()
