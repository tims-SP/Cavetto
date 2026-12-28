"""Replay two local Preview restarts offline. No browser or network access."""
import argparse
import copy
import importlib.util
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("paired", HERE / "verify.py")
paired = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(paired)
check = paired.check
sha = paired.fingerprint
RESTART = "ca8cb63745dad737a25601357cf4121409472c025a9dd3a53c1f7672f92dc0e6"
PHASES = ("startup", "running")
SUFFIXES = ("01-offline", "02-restarted", "04-ready", "05-collections", "06-hud")


def original(root, data):
    samples, identities = [], set()
    for i in (1, 2):
        folder = root / f"r{i}"
        report, outcome = folder / "report.json", folder / "restart.json"
        raw, row = (json.loads(p.read_bytes()) for p in (report, outcome))
        check((root / f"r{i}.status").read_text().strip() == "0" and row["complete"] is True
              and row["viaRetry"] is True and row["firstDocumentStatus"] == 200 and row["exitBeforeSend"] is True
              and row["pageErrors"] == row["unexpectedOrigins"] == 0, "incomplete trial")
        check(raw["inputs"] == paired.inputs(data, "packaged") and raw["scripts"] == data["scripts"]
              and row["browser"] == raw["browser"] == data["browser"] and row["package"] == data["archives"]
              and row["revision"] == data["revision"] and row["before"] == row["afterFiles"], "original inputs")
        stages = row["stages"]
        expected = ["startup modules ready before controller request reaches server", "launch local bridge 2",
                    "startup recovery via Try again", "startup five CLI inputs", "startup HUD input",
                    "running application has complete frame receipts", "running service offline",
                    "launch local bridge 3", "running recovery via Try again", "running five CLI inputs",
                    "running HUD input", "all owned children retired"]
        check([s for s in stages if s in expected] == expected, "interruption order")
        images = {f"{key}-{suffix}": sha(folder / f"{key}-{suffix}.png") for key in PHASES for suffix in SUFFIXES}
        check(images == row["screenshots"] and sha(root / "restart.py") == row["driver"], "original files")
        trial = dict(report=sha(report), observation=sha(outcome), wrapper=row["driver"], inputs=row["before"],
                     services=row["processes"], images=images, consoleErrors=row["consoleErrors"])
        for phase in PHASES:
            capture = row["captures"][phase]
            check(capture["retryWithin30s"] is True and capture["complete"] is True
                  and capture["down"] == capture["beforeInput"]
                  and capture["freshBridge"] == capture["beforeInputBridge"], "before Retry")
            key = raw[phase]["pageBootSha256"]
            check(key not in identities and len(key) == 64, "reused document")
            identities.add(key)
            trial[phase] = {k: capture[k] for k in (
                "down", "freshBridge", "observationMs", "automaticRequest", "mode", "document", "connectionFailures",
                "recovered", "initialSlider", "actions", "after", "hud", "pixels", "newBoot")}
            trial[phase]["page"] = paired.page_record(raw[phase])
        trial["running"]["replacedWorker"] = row["captures"]["running"]["replacedWorker"]
        samples.append(trial)
    return dict(revision=data["revision"], browser=data["browser"], samples=samples)


def replay(data, proof):
    check((proof["revision"], proof["browser"]) == (data["revision"], data["browser"]), "origin")
    left, right = proof["samples"]
    check(left["wrapper"] == right["wrapper"] and left["report"] != right["report"]
          and left["observation"] != right["observation"], "independent trials")
    late = []
    for index, trial in enumerate(proof["samples"], 1):
        setup = trial["inputs"]
        check(setup["inputDigest"] == data["packaged"]["inputDigest"] and setup["scripts"] == data["drivers"]
              and setup["packageFiles"] == 47 and setup["allFiles"] == 49 and setup == left["inputs"], "package")
        for i, process in zip(range(1, 4), trial["services"], strict=True):
            check(process["boot"] == i and process["initialRandomWeb"] is (i == 1)
                  and all(process[k] is True for k in ("ready", "verifiedOrigin", "randomControl", "readyRetired"))
                  and process["exit"] == 0 and not process.get("forced"), "child shutdown")
        for phase in PHASES:
            row, images = trial[phase], trial["images"]
            early = phase == "startup"
            check(images[phase + "-01-offline"] == images[phase + "-02-restarted"] ==
                  sha(HERE / (phase + "-disconnected.png")), "failure PNG")
            hint = "host guidance" if early else "controller closed"
            check(row["down"] == dict(hint=hint, workers=0 if early else 1, hudInert=True, hudVisible=False,
                  banner=False, startupVisible=True, startFailedTitle=True, retry=True)
                  and row["connectionFailures"] == (["refused"] if early else []), "fault")
            check(row["freshBridge"] == dict(frame=0, revision=0, nodes=0, telemetry=0)
                  and row["observationMs"] >= 3000 and row["automaticRequest"] is False, "reconnection")
            check(row["mode"] == "Try again" and row["document"] == dict(status=200, originUnchanged=True)
                  and row["newBoot"] is True and (early or row["replacedWorker"] is True), "navigation")
            page = row["page"]
            last, extra, ahead, gaps = paired.check_page(page, 0)
            check(page["firstFrame"] <= row["recovered"]["frame"] < page["actions"][0][2]
                  and row["after"]["frame"] == last, "frame boundaries")
            for state, rev in ((row["recovered"], 1), (row["after"], 6)):
                check(state["revision"] == rev and state["workers"] == state["generation"] == 1
                      and state["workerBooted"] is True and state["backend"] == "rune" and state["renderer"] == "cpu"
                      and state["overlayHidden"] is True and state["hudInert"] is False and state["nodeCount"] > 0,
                      "application")
            check(row["initialSlider"] == 65 and row["actions"] == dict(count=5, finalSlider=70, finalRevision=6,
                  lastHostFrame=last, extra=extra, ahead=ahead, gaps=gaps) and row["pixels"]["changedLumaPixels"] > 0
                  and row["hud"] == dict(opened=True, closedByEscape=True, revision=6, pageFrame=last), "controls")
            late.extend((index, phase, n, action[9]) for n, action in enumerate(page["actions"], 1) if action[9] > 1200)
    check(late == [(2, "startup", 5, 1739.68)], "long input")
    check(right["startup"]["page"]["actions"][4][6:9] == [1117.085, 53.525, 634.905], "long input intervals")


def negatives(data, proof):
    cases = [
        (lambda p, r: p["samples"].__setitem__(0, p["samples"][1]), "independent trials"),
        (lambda p, r: p["samples"][0]["services"][1].update(exit=1), "child shutdown"),
        (lambda p, r: p["samples"][0]["startup"].update(connectionFailures=[]), "fault"),
        (lambda p, r: p["samples"][1]["inputs"].update(inputDigest=data["tools"]["inputDigest"]), "package"),
        (lambda p, r: r.update(automaticRequest=True), "reconnection"),
        (lambda p, r: r["document"].update(originUnchanged=False), "navigation"),
        (lambda p, r: r.update(mode="manual reload"), "navigation"),
        (lambda p, r: r.update(replacedWorker=False), "navigation"),
        (lambda p, r: r["after"].update(workers=2), "application"),
        (lambda p, r: r["page"]["actions"][0].__setitem__(0, 1), "frame order"),
        (lambda p, r: r["hud"].update(opened=False), "controls"),
        (lambda p, r: p["samples"][1]["startup"]["page"]["actions"][4].__setitem__(9, 1100), "long input"),
    ]
    for change, reason in cases:
        candidate = copy.deepcopy(proof)
        change(candidate, candidate["samples"][1]["running"])
        try:
            replay(data, candidate)
        except ValueError as error:
            check(str(error) == reason, "wrong rejection")
            continue
        raise ValueError("accepted " + reason)
    print(len(cases), "restart negative controls passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--reports", type=Path, help="original two restart trials")
    args = parser.parse_args()
    path, summary = HERE / "restart.json", HERE / "summary.json"
    check(sha(path) == RESTART and sha(summary) == paired.SNAPSHOT, "snapshot SHA-256")
    proof, data = (json.loads(p.read_bytes()) for p in (path, summary))
    paired.replay(data)
    retry = HERE / "retry.json"
    check(sha(retry) == paired.RETRY_SHA and proof["samples"][0]["inputs"] ==
          json.loads(retry.read_bytes())["before"], "same staged input set")
    replay(data, proof)
    if args.reports:
        check(original(args.reports, data) == proof, "original restart reports")
    if args.self_test:
        negatives(data, proof)
    print("2 trials, 6 clean exits, 4 Retry navigations, 20 inputs, 1 input-to-draw over 1200 ms")


if __name__ == "__main__":
    main()
