"""Replay the archived Chromium CPU sample. No browser or network is needed."""
import argparse
from hashlib import file_digest, sha256
import json
import math
from pathlib import Path

SNAPSHOT = "475bda740e66942721a0d8522a00cf3a1db0b40ec3366a29add1597a0bf197b4"
LABELS = ("load1", "load2", "load3", "quiet1", "quiet2", "quiet3")
TARGETS = ["showcase-slider-inc", "showcase-input", "showcase-checkbox", "showcase-switch", "tab-collections-btn"]
COLUMNS = ["revision", "hostFrame", "firstDrawn", "acknowledged", "returned", "inFlight",
           "dispatchAndWaitMs", "commitCallMs", "commitToDrawMs", "inputToDrawMs"]
TIMEOUT = {"phase": "cold", "stage": "startup state", "type": "TimeoutError"}


def check(condition, where):
    if not condition:
        raise ValueError(where)


def number(value):
    return type(value) in (int, float) and math.isfinite(value) and 0 <= value < 2**53


def check_page(page, name):
    offset = page["pageOffset"]
    check(type(offset) is int and (offset == 0 if name == "cold" else offset > 0), "page offset")
    check(all(number(page[key]) for key in ("firstFrameMs", "interactiveMs", "workerBootMs"))
          and 0 < page["firstFrameMs"] <= page["interactiveMs"], "startup timing")
    previous = page["firstFrame"]
    check(type(previous) is int and previous > 0, "first frame")
    last_host = previous + offset
    extra = 0
    for revision, row in zip(range(2, 7), page["actions"], strict=True):
        rev, host, drawn, ack, returned, pending, dispatch, call, paint, elapsed = row
        check(all(type(x) is int for x in (*row[:5], *pending)), "integer identifiers")
        check(rev == revision and previous < drawn <= ack <= returned and last_host < host, "frame order")
        # These samples contain at most one extra acknowledged delivery. A gap
        # between two observations is never evidence for an intermediate frame.
        check((pending == [] and ack == returned) or (pending == [returned] and returned == ack + 1),
              "extra delivery")
        check(host in {max(offset + n, returned) for n in (ack, *pending)}, "bridge result")
        check(all(number(x) for x in row[6:]) and call <= dispatch and call + paint <= elapsed + 0.002,
              "overlapping timing intervals")
        extra += len(pending)
        previous, last_host = returned, host
    return extra


def check_run(trial, workers):
    duration = trial["elapsedMs"] / 1000
    check(number(trial["elapsedMs"]) and duration > 0 and number(trial["cpuMicros"]), "measurement")
    load = trial["leases"]
    total, local = load["allPeak"], load["fieldPeak"]
    check(type(total) is type(local) is int and 0 <= local <= total <= 25, "peak")
    check(local <= 2 * workers and (local > 0) == trial["label"].startswith("load"), "field overlap")
    for prefix in ("all", "field"):
        seconds = load[prefix + "Seconds"]
        peak = load[prefix + "Peak"]
        check(number(seconds) and seconds <= duration * peak + 0.02 and (seconds > 0) == (peak > 0),
              "lease seconds")
    check(load["fieldSeconds"] <= load["allSeconds"], "lease subset")
    if workers == 25 and trial["label"] == "load1":
        check(trial.get("failure") == TIMEOUT and not {"cold", "warm"}.intersection(trial), "first failure")
        return 0, 0
    check("failure" not in trial, "unexpected failure")
    return 1, sum(check_page(trial[key], key) for key in ("cold", "warm"))


def compare_original(raw, trial):
    if "failure" in trial:
        check(raw.get("failure") == TIMEOUT and raw["cold"] == {} and "warm" not in raw, "original failure")
        return
    check("failure" not in raw and raw["cold"]["pageBootSha256"] != raw["warm"]["pageBootSha256"], "reload")
    for name in ("cold", "warm"):
        page, source = trial[name], raw[name]
        first = source["firstContentFrame"]
        check(first["renderer"] == source["renderer"] == "cpu" and first["revision"] == 1
              and first["frameSeq"] == page["firstFrame"], "first content")
        check(source["firstFrameMs"] == page["firstFrameMs"]
              and source["firstInteractiveMs"] == page["interactiveMs"]
              and round(source["spiderMonkeyBoot"]["workerBootMs"], 3) == page["workerBootMs"], "original timing")
        for target, action, row in zip(TARGETS, source["actions"], page["actions"], strict=True):
            rev, host, drawn, ack, returned, pending, *times = row
            timing = action["browserTiming"]
            check(action["target"] == target and action["frameChanged"] is True and action["sceneRevision"] == rev
                  and action["frameId"] == f"web-frame-{host}" and action["frameReceipt"] == {
                      "status": "complete", "scene_revision": rev, "frame_id": action["frameId"]}, "complete receipt")
            check(timing["generation"] == 1 and timing["pageFrameOffset"] == page["pageOffset"]
                  and timing["firstDrawnFrame"] == drawn and timing["acknowledgedPageFrame"] == ack
                  and timing["returnedPageFrame"] == returned and timing.get("inFlightPageFrames", []) == pending
                  and [timing[k] for k in COLUMNS[6:]] == times, "original action")


def replay(data, reports=None):
    check(data["cores"] == 4 and data["renderer"] == "cpu" and data["profile"] == "debug", "conditions")
    check(data["order"] == TARGETS and data["columns"] == COLUMNS and len(data["inputs"]) == 37, "layout")
    seen = set()
    completed = extra = 0
    for index, (driver, workers) in enumerate(zip(data["drivers"], (25, 4), strict=True)):
        check(driver["workers"] == workers, "local worker limit")
        for trial, label in zip(driver["trials"], LABELS, strict=True):
            check(trial["label"] == label and trial["report"] not in seen, "trial identity")
            seen.add(trial["report"])
            if reports:
                raw = (reports[index] / label / "out" / "report.json").read_bytes()
                check(sha256(raw).hexdigest() == trial["report"], "original report")
                record = json.loads(raw)
                check(record["inputs"] == data["inputs"] and record["browser"] == data["browser"]
                      and record["scripts"] == driver["scripts"], "original inputs")
                compare_original(record, trial)
            count, additional = check_run(trial, workers)
            completed += count
            extra += additional
    check((len(seen), completed, extra) == (12, 11, 6), "trial totals")
    print(f"{completed}/12 pairs, {completed * 2 * len(TARGETS)} inputs, {extra} extra acknowledgements, 1 timeout")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kit", type=Path, help="original Linux DevKit tar.gz")
    parser.add_argument("--reports", type=Path, nargs=2, metavar=("EARLY", "LATE"),
                        help="directories containing the two sets of six original reports")
    options = parser.parse_args()
    raw = Path(__file__).with_name("summary.json").read_bytes()
    check(sha256(raw).hexdigest() == SNAPSHOT, "summary SHA-256")
    data = json.loads(raw)
    if options.kit:
        with options.kit.open("rb") as stream:
            check(file_digest(stream, "sha256").hexdigest() == data["kitSHA256"], "DevKit SHA-256")
    replay(data, options.reports)


if __name__ == "__main__":
    main()
