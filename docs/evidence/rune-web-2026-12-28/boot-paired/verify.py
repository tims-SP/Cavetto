"""Check the frozen Chromium Preview pairs and optional original reports offline."""
import argparse
import copy
from hashlib import file_digest, sha256
import json
import math
from pathlib import Path
import re
from statistics import median
import tarfile

SNAPSHOT = "112efa675b4e928687ad3d31ceed353ebf0f97d6d06dab0d30cb277ed230c120"
REVISION = "90ab762247c4db20a98223c317644c412cf88ec1"
OLD_SUMMARY = "475bda740e66942721a0d8522a00cf3a1db0b40ec3366a29add1597a0bf197b4"
OLD_INPUTS = "594b534e6bf29a6cfcedc99ff35524c8536a0c3b2180519ae909a8e7c38da569"
TRIPLE = ["uikit-showcase.debug.js" + suffix for suffix in ("", ".manifest.json", ".map")]
LABELS = ("quiet1", "quiet2", "quiet3", "load1", "load2", "load3")
PHASES = ("cold", "warm")
BATCHES = ("tools", "packaged")
PACKAGES = ("linux", "web")
HISTORY = {"cavetto-dev", "cavetto-web-bridge", "cavetto_spidermonkey.wasm", "cavetto-wasi.js"}
TARGETS = ["showcase-slider-inc", "showcase-input", "showcase-checkbox", "showcase-switch", "tab-collections-btn"]
TIMES = ["dispatchAndWaitMs", "commitCallMs", "commitToDrawMs", "inputToDrawMs"]
COLUMNS = ["revision", "hostFrame", "drawn", "acknowledged", "returned", "inFlight", *TIMES, "cliMs", "frameConfirmMs"]
RETRIES = ("missing_module", "disconnected", "wasm_retry_before_ack", "extra_tab_blocked")


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(entries):
    return sha256(json.dumps(entries, sort_keys=True).encode()).hexdigest()


def fingerprint(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def positive(n):
    return type(n) is int and 0 < n < 2**53


def ms(x):
    return type(x) in (int, float) and math.isfinite(x) and 0 <= x < 2**53


def page_record(page):
    first = page["firstContentFrame"]
    check(page["renderer"] == first["renderer"] == "cpu" and positive(first["revision"])
          and first["revision"] == 1, "first content")
    actions = page["actions"]
    offset = actions[0]["browserTiming"]["pageFrameOffset"]
    rows = []
    for target, action in zip(TARGETS, actions, strict=True):
        receipt, timing = action["frameReceipt"], action["browserTiming"]
        rev, frame = action["sceneRevision"], action["frameId"]
        check(action["target"] == target and action["frameChanged"] is True and positive(rev)
              and positive(receipt["scene_revision"]) and receipt == {
                  "status": "complete", "scene_revision": rev, "frame_id": frame
              } and re.fullmatch(r"web-frame-[1-9][0-9]*", frame), "original receipt")
        check(positive(timing["generation"]) and timing["generation"] == 1
              and type(timing["pageFrameOffset"]) is int and timing["pageFrameOffset"] == offset, "origin")
        rows.append([rev, int(frame[10:]), timing["firstDrawnFrame"], timing["acknowledgedPageFrame"],
                     timing["returnedPageFrame"], timing.get("inFlightPageFrames", []),
                     *(timing[k] for k in TIMES), action["cliMs"], action["frameConfirmMs"]])
    return dict(firstFrame=first["frameSeq"], firstFrameMs=page["firstFrameMs"],
                interactiveMs=page["firstInteractiveMs"], workerBootMs=round(page["spiderMonkeyBoot"]["workerBootMs"], 3),
                offset=offset, actions=rows)


def check_page(page, expected_offset):
    first, interactive, worker = (page[k] for k in ("firstFrameMs", "interactiveMs", "workerBootMs"))
    check(all(map(ms, (first, interactive, worker))) and 0 < first <= interactive and worker > 0, "startup")
    prev, offset = page["firstFrame"], page["offset"]
    check(positive(prev) and type(offset) is int and offset == expected_offset, "reload offset")
    last = prev + offset
    extra = ahead = gaps = 0
    for expected, row in zip(range(2, 7), page["actions"], strict=True):
        rev, host, drawn, ack, returned, flight, dispatch, call, paint, elapsed, cli, confirm = row
        check(type(flight) is list and len(flight) <= 8 and all(map(positive, [*row[:5], *flight])), "counters")
        check(rev == expected and prev < drawn <= ack <= returned and host > last, "frame order")
        check(all(a < b <= returned for a, b in zip([ack, *flight], flight)), "in-flight order")
        # The bridge may still have the earlier ACK even if another frame was confirmed in transit.
        check(host in {max(offset + f, returned) for f in (ack, *flight)}, "unconfirmed bridge frame")
        check(all(map(ms, row[6:])) and call <= dispatch and call + paint <= elapsed + 0.002, "page clock")
        prev, last = returned, host
        extra += len(flight)
        ahead += int(not flight and ack < returned)
        gaps += int(any(y > x + 1 for x, y in zip([ack, *flight], flight)))
    return last, extra, ahead, gaps


def retry_record(raw, data):
    check(raw["browser"] == data["browser"] and raw["target"] == "web", "Notes target")
    shared = {k: v for k, v in inputs(data, "tools").items() if k not in TRIPLE}
    versions = {n if n.startswith("pkg/snippets/") else Path(n).name: v for n, v in raw["versions"].items()}
    check(len(shared) == 34 and shared.items() <= versions.items(), "Notes shared inputs")
    events = raw["events"]
    names = [e["event"] for e in events]
    check(names.count("startup-retried") == 1 and names[-1] == "passed", "retry evidence")
    indexes = [names.index(k) for k in ("startup-retried", "started", "typed", "refreshed", "saved-and-restored")]
    check(indexes == sorted(indexes) and all(e["target"] == "web" for e in events), "retry sequence")
    retry, boot, typed, refresh, _ = [events[i] for i in indexes]
    check(boot["watch"] is True and boot["backend"] == refresh["backend"] == "rune"
          and boot["renderer"] == refresh["renderer"] == "cpu", "Notes runtime")
    return dict(sharedDigest=digest(shared), eventCount=len(events), consoleErrors=names.count("browser-console-error"),
                retry={k: retry[k] for k in RETRIES}, firstFrame=boot["frame"], refreshedFrame=refresh["frame"],
                workerReplaced=refresh["worker_replaced"], fastKeys=typed["fast_keys"], unicode=typed["unicode_insert"])


def inputs(data, name):
    return data["common"] | {"cavetto-dev": data[name]["cli"]}


def compare_history(data, path=None):
    # Compare both sets with the same earlier startup archive. No release manifest enters these flags.
    before = data["common"] | data["earlierValues"]
    check(digest(before) == OLD_INPUTS and set(data["earlierValues"]) == HISTORY, "historical inputs")
    for name in BATCHES:
        current, batch = inputs(data, name), data[name]
        check({k for k in current if current[k] != before[k]} == HISTORY, "historical delta")
        check(batch["matchesArchivedInputs"] is (current == before), "historical comparison")
        check(batch["matchesArchivedTriple"] is all(current[k] == before[k] for k in TRIPLE), "historical demo")
    if path:
        raw = path.read_bytes()
        check(sha256(raw).hexdigest() == OLD_SUMMARY, "historical SHA-256")
        archive = json.loads(raw)
        driver = archive["drivers"][0]
        first = driver["trials"][0]
        check(archive["inputs"] == before and data["earlierFailure"] == {
            "revision": driver["commit"], "label": first["label"],
            "report": first["report"], "failure": first["failure"]}, "original history")


def public_key(name):
    return name[name.index("pkg/snippets/"):] if "pkg/snippets/" in name else Path(name).name


def inventory(path, *, package=False):
    # Never open paths listed in the original manifests.
    entries = {}
    for line in path.read_text().splitlines():
        sha, name = line.split("  ", 1)
        key = name.removeprefix("./") if package else public_key(name)
        check(key not in entries or entries[key] == sha, "ambiguous inventory")
        entries[key] = sha
    return entries


def compare_inventory(data, platform, entries):
    package = data["archives"][platform]
    check(len(entries) == package["files"] and digest(entries) == package["manifest"], "package inventory")
    if platform == "linux":
        check(entries["cavetto-dev"] == data["packaged"]["cli"], "packaged CLI")
    else:
        assets = {public_key(k): v for k, v in entries.items()}
        check(len(assets) == len(entries) and data["common"].items() <= assets.items(), "shared package assets")


def compare_archives(paths, data):
    for platform, path in zip(PACKAGES, paths, strict=True):
        check(fingerprint(path) == data["archives"][platform]["sha256"], "package SHA-256")
        entries = {}
        # Read regular files from the pinned archive without extracting any paths.
        with tarfile.open(path, "r|gz") as archive:
            for member in archive:
                if member.isdir():
                    continue
                key = member.name.removeprefix("./")
                check(member.isfile() and key not in entries, "archive member")
                with archive.extractfile(member) as stream:
                    entries[key] = file_digest(stream, "sha256").hexdigest()
        compare_inventory(data, platform, entries)


def failed_launches(folder, data):
    proof = data["launchFailure"]
    check(fingerprint(folder / "paired.json") == proof["pairedSHA256"]
          and fingerprint(folder / "pairs.py") == proof["wrapperSHA256"], "first package attempt")
    failed = json.loads((folder / "paired.json").read_bytes())
    check(failed["quotaCores"] == data["quotaCores"] and failed["completedPairs"] == 0 and failed["fullyTimed"] is False
          and failed["drivers"] == data["drivers"] and set(failed["trials"]) == set(LABELS), "failure scope")
    for name in LABELS:
        src = folder / name
        log = (src / "log").read_bytes()
        check((src / "exit").read_text().strip() == "1" and failed["trials"][name]["exit"] == 1
              and failed["trials"][name]["invalid"] == "FileNotFoundError"
              and int((src / "load-count").read_text()) == (2 if name.startswith("load") else 0)
              and not (src / "out" / "report.json").exists() and b"BrowserType.launch" in log
              and b"Socket path too long" in log and sha256(log).hexdigest() == proof["logs"][name],
              "launch failure")


def compare_batch(folder, data, name, identities):
    batch = data[name]
    check(fingerprint(folder / "paired.json") == batch["pairedSHA256"]
          and fingerprint(folder / "pairs.py") == batch["wrapperSHA256"], "pairing")
    paired = json.loads((folder / "paired.json").read_bytes())
    check(set(paired["trials"]) == set(LABELS) and paired["inputCount"] == 37
          and paired["completedPairs"] == 6 and paired["fullyTimed"] is True, "original pair count")
    for key in ("drivers", "browser", "renderer", "quotaCores"):
        check(data[key] == paired[key], "paired provenance")
    for key in ("inputDigest", "matchesArchivedInputs", "matchesArchivedTriple"):
        check(batch[key] == paired[key], "original comparisons")
    for record in batch["trials"]:
        src = folder / record["label"]
        raw = (src / "out" / "report.json").read_bytes()
        pair = paired["trials"][record["label"]]
        check(pair["complete"] is True and pair["exit"] == 0 and pair["cpuPct"] == record["cpuPct"]
              and sha256(raw).hexdigest() == record["report"] == pair["reportSHA256"], "original report")
        original = json.loads(raw)
        check("failure" not in original and original["inputs"] == inputs(data, name)
              and original["browser"] == data["browser"] and original["scripts"] == data["scripts"], "original inputs")

        def read(key):
            return (src / key).read_text().strip()

        def usage(key):
            return int(dict(line.split() for line in read(key).splitlines())["usage_usec"])

        check(read("exit") == "0" and read("type") == "external" and int(read("load-count")) == record["workers"]
              and round((float(read("end")) - float(read("start"))) * 1e6) == record["elapsedUs"]
              and usage("after") - usage("before") == record["cpuUs"], "original load")
        for phase in PHASES:
            page = original[phase]
            key = page["pageBootSha256"]
            check(re.fullmatch("[0-9a-f]{64}", key) and key not in identities, "reused page")
            identities.add(key)
            check(page_record(page) == record[phase], "original page")


def compare_original(root, data):
    for stage in ("startup-pairs", "web-project", "boot-stage51", "startup-package51b"):
        check((root / (stage + ".status")).read_text().strip() == "0", "driver exit")
    package = root / "pack-runtime"
    actual = inputs(data, "packaged")
    check(actual == json.loads((package / "inputs.json").read_bytes())
          and actual.items() <= inventory(package / "files.sha256").items(), "staged package")
    kit = inventory(root / "release-tools.sha256")
    check({k: v for k, v in inputs(data, "tools").items() if k not in TRIPLE}.items() <= kit.items(), "tool kit")
    recorded = inventory(root / "artifacts.sha256")
    for platform, filename in zip(PACKAGES, ("interactive-linux-x86_64.tar.gz", "interactive-web-wasm32.tar.gz")):
        check(data["archives"][platform]["sha256"] == recorded[filename], "original archive identity")
        compare_inventory(data, platform, inventory(root / (platform + "-package.sha256"), package=True))
    first, latest = root / "boot-archive51", root / "b51"
    for folder in (root / "boot", first, latest):
        check((folder / "revision").read_text().strip() == data["revision"]
              and (folder / "cpu.max").read_text().split() == ["400000", "100000"]
              and (data["scripts"] | {"pairs.py": fingerprint(folder / "pairs.py")}).items()
              <= inventory(folder / "driver.sha256").items()
              and inventory(folder / "demo.sha256") == {k: data["common"][k] for k in TRIPLE}, "origin")
    check((first / "pairs.py").read_bytes().replace(b"'boot-archive51'", b"'b51'") ==
          (latest / "pairs.py").read_bytes(), "retry driver changed")
    failed_launches(first, data)
    identities = set()
    compare_batch(root / "boot", data, "tools", identities)
    compare_batch(latest, data, "packaged", identities)
    notes = root / "web-project"
    raw = (notes / "out" / "results" / "summary.json").read_bytes()
    check((notes / "revision").read_text().strip() == data["revision"]
          and inventory(notes / "driver.sha256")["run-web-project.py"] == data["notesDriver"]
          and sha256(raw).hexdigest() == data["notesSHA256"]
          and retry_record(json.loads(raw), data) == data["notes"], "original Notes")


def replay(data):
    check(data["revision"] == REVISION and data["browser"] == "156.0.8078.79"
          and data["renderer"] == "cpu" and data["quotaCores"] == 4, "environment")
    check(data["columns"] == COLUMNS and data["order"] == TARGETS, "layout")
    check(len(data["scripts"]) == 6 and digest(data["scripts"]) == data["drivers"], "drivers")
    check(len(data["common"]) == 36 and "cavetto-dev" not in data["common"]
          and data["tools"]["cli"] != data["packaged"]["cli"], "two distinct CLIs")
    for name in BATCHES:
        check(digest(inputs(data, name)) == data[name]["inputDigest"], "37 inputs")
    linux, web = (data["archives"][key] for key in PACKAGES)
    check((linux["files"], web["files"]) == (13, 48) and linux["cli"] == data["packaged"]["cli"]
          and digest(data["common"]) == web["inputsDigest"], "package sources")
    compare_history(data)
    history = data["earlierFailure"]
    check(history["revision"].startswith("6530d4f0") and history["label"] == "load1"
          and history["failure"] == {"phase": "cold", "stage": "startup state", "type": "TimeoutError"},
          "earlier failure")
    failure = data["launchFailure"]
    check(failure["stage"] == "chromium.launch" and failure["error"] == "Socket path too long"
          and set(failure["logs"]) == set(LABELS) and failure["exits"] == [1] * 6
          and failure["reports"] == 0, "pre-navigation failures")
    reports = {history["report"]}
    for name in BATCHES:
        extra = ahead = gaps = 0
        for label, trial in zip(LABELS, data[name]["trials"], strict=True):
            sha = trial["report"]
            check(trial["label"] == label and sha not in reports and re.fullmatch("[a-f0-9]{64}", sha), "unique report")
            reports.add(sha)
            check(type(trial["workers"]) is int and trial["workers"] == (2 if label.startswith("load") else 0)
                  and positive(trial["cpuUs"]) and positive(trial["elapsedUs"])
                  and round(trial["cpuUs"] * 100 / (trial["elapsedUs"] * 4), 2) == trial["cpuPct"], "load pairing")
            offset = 0
            for phase in PHASES:
                offset, confirmed, later, skipped = check_page(trial[phase], offset)
                extra += confirmed
                ahead += later
                gaps += skipped
        check((extra, ahead, gaps) == ((17, 17, 0) if name == "tools" else (12, 5, 1)), "observed deliveries")
    notes = data["notes"]
    shared = {k: v for k, v in inputs(data, "tools").items() if k not in TRIPLE}
    check(len(shared) == 34 and digest(shared) == notes["sharedDigest"]
          and all(notes["retry"][k] is True for k in RETRIES), "retry details")
    check(notes["eventCount"] == 64 and notes["consoleErrors"] == 7 and notes["fastKeys"] == 10
          and notes["workerReplaced"] is True and notes["unicode"] is True
          and 0 < notes["firstFrame"] < notes["refreshedFrame"], "Notes observation")


def negative_controls(original):
    # Exercise the checks inside the file checksum, in memory only.
    rejected = 0

    def reject(change, reason):
        nonlocal rejected
        sample = copy.deepcopy(original)
        change(sample, sample["tools"]["trials"][0])
        try:
            replay(sample)
        except ValueError as error:
            check(str(error) == reason, "unexpected rejection")
            rejected += 1
            return
        raise ValueError(f"accepted {reason}")

    def unconfirmed(_, trial):
        row = next(r for r in trial["warm"]["actions"] if r[3] < r[4] and not r[5])
        row[1] = trial["warm"]["offset"] + row[4]

    def missing_ack(data, _):
        page = data["packaged"]["trials"][-1]["warm"]
        row = page["actions"][1]
        row[1] = page["offset"] + row[3] + 1  # Only frames 30 and 32 were acknowledged.

    def change_row(phase, index, column, value):
        def change(_, trial):
            trial[phase]["actions"][index][column] = value
        return change

    reject(lambda d, t: d["scripts"].update(other=""), "drivers")
    reject(lambda d, t: d.update(earlierValues={"cavetto-dev": d["packaged"]["cli"]}), "historical inputs")
    reject(lambda d, t: d["earlierValues"].pop("cavetto-web-bridge"), "historical inputs")
    for name in BATCHES:
        reject(lambda d, t: d[name].update(matchesArchivedInputs=True), "historical comparison")
        reject(lambda d, t: d[name].update(matchesArchivedTriple=False), "historical demo")
    reject(lambda d, t: d["packaged"].update(cli=d["tools"]["cli"]), "two distinct CLIs")
    reject(lambda d, t: d["archives"]["linux"].update(cli=d["tools"]["cli"]), "package sources")
    reject(lambda d, t: d["common"].update({TRIPLE[0]: "0" * 64}), "37 inputs")
    reject(lambda d, t: d["earlierFailure"].update(failure={}), "earlier failure")
    reject(lambda d, t: d["launchFailure"]["logs"].pop("quiet2"), "pre-navigation failures")
    reject(lambda d, t: t.update(report=d["packaged"]["trials"][1]["report"]), "unique report")
    reject(lambda d, t: t.update(workers=2), "load pairing")
    reject(lambda d, t: t.update(cpuUs=t["cpuUs"] // 2), "load pairing")
    reject(lambda d, t: t["warm"].update(offset=0), "reload offset")
    reject(change_row("cold", 0, 0, 1), "frame order")
    reject(change_row("cold", 0, 5, [14, 14]), "in-flight order")
    reject(change_row("warm", -1, 1, 1), "frame order")
    reject(unconfirmed, "unconfirmed bridge frame")
    reject(missing_ack, "unconfirmed bridge frame")
    reject(change_row("cold", 0, 9, 0), "page clock")
    reject(lambda d, t: d["notes"]["retry"].update(disconnected=False), "retry details")
    print(rejected, "negative controls passed")


RETRY_SHA = "8286303c2ae379070532c4cf644f5464c14b806bf80564b19fe820791f1c3284"
FAULTS = [("local-module", "JavaScript modules"), ("state", "local preview host"), ("wasm", "SpiderMonkey WebAssembly")]
IMAGES = ["01-local-module", "02-state", "03-wasm", "04-ready", "05-collections", "06-hud"]


def recovered_original(root, data):
    attempts, pages = [], set()
    stages = ["original package identity", "loopback bridge", "isolated browser", "first navigation"]
    for name, _ in FAULTS:
        stages.extend(["reject " + name, "click retry " + name])
    stages.append("recovered frame and worker")
    done = ["five original control inputs", "HUD interaction", "page preserved", "browser and bridge closed"]
    for i in (1, 2, 3):
        folder = root / f"r{i}"
        path, stats = folder / "report.json", folder / "retry.json"
        sample, row = (json.loads(p.read_bytes()) for p in (path, stats))
        first = i == 1
        check(fingerprint(root / ("retry.py" if first else "retry2.py")) == row["driver"], "retry driver")
        check((root / f"r{i}.status").read_text().strip() == ("1" if first else "0")
              and row["stages"] == (stages if first else stages + done), "retry sequence")
        check(row["revision"] == data["revision"] and sample["inputs"] == inputs(data, "packaged")
              and sample["browser"] == data["browser"] == row["browser"] and row["package"] == data["archives"]
              and sample["scripts"] == data["scripts"] and row["before"] == row["afterFiles"], "retry inputs")
        names = IMAGES[:3] + ["failure"] if first else IMAGES
        check({n: fingerprint(folder / (n + ".png")) for n in names} == row["screenshots"], "observations")
        common = {k: row[k] for k in ("revision", "browser", "before", "failures", "telemetry")}
        if first:
            result = common
        check(common == result and row["unexpectedOrigins"] == row["pageErrors"] == 0, "retry environment")
        record = dict(report=fingerprint(path), observation=fingerprint(stats), wrapper=row["driver"],
                      images=row["screenshots"], consoleErrors=row["consoleErrors"])
        if first:
            check("recovered" not in sample and "recovered" not in row, "incomplete first attempt")
            record["failure"] = {k: row["failure"][k] for k in ("type", "stage")}
        else:
            check(row["complete"] is True and row["bridgeExit"] == 0, "retry completion")
            raw = sample["recovered"]
            key = raw["pageBootSha256"]
            check(re.fullmatch("[0-9a-f]{64}", key) and key not in pages, "duplicate page")
            pages.add(key)
            record.update(page=page_record(raw), overlapMs=round(raw["overlapMs"], 3))
            record.update({k: row[k] for k in ("recovered", "after", "actions", "hud", "pixels")})
        attempts.append(record)
    return dict(**result, attempts=attempts)


def recover(data, proof):
    setup = proof["before"]
    check(proof["revision"] == REVISION and proof["browser"] == data["browser"]
          and setup["inputDigest"] == data["packaged"]["inputDigest"] and setup["scripts"] == data["drivers"]
          and (setup["packageFiles"], setup["allFiles"]) == (47, 49), "recovery inputs")
    expected = [dict(fault=n, expectedHint=h, requestsBlocked=1, retryVisible=True, frame=0, workers=0, hudInert=True)
                for n, h in FAULTS]
    check(digest(proof["failures"]) == digest(expected), "fault sequence")
    check(digest(proof["telemetry"]) == digest(dict(status=503, guidanceBeforeReply=True)), "guidance")
    failed, one, two = proof["attempts"]
    check(failed["failure"] == dict(stage="recovered frame and worker", type="TimeoutError")
          and failed["images"]["failure"] == failed["images"][IMAGES[0]] and "page" not in failed, "retry timeout")
    check(failed["wrapper"] != one["wrapper"] == two["wrapper"]
          and len({a["report"] for a in proof["attempts"]}) == 3, "distinct attempts")
    for name in IMAGES[:5]:
        source = Path(__file__).with_name(name + ".png")
        check(fingerprint(source) == one["images"][name], "retry PNG")
    for attempt in (one, two):
        images = attempt["images"]
        check(set(images) == set(IMAGES) and len(set(images.values())) == 6
              and all(images[k] == failed["images"][k] for k in IMAGES[:3]), "error pages")
        page, ready, end = attempt["page"], attempt["recovered"], attempt["after"]
        last, extra, ahead, gaps = check_page(page, 0)
        check(0 < attempt["overlapMs"] and page["firstFrame"] <= ready["frame"] < page["actions"][0][2]
              and last == end["frame"], "recovery frames")
        for state, rev in ((ready, 1), (end, 6)):
            check(state["backend"] == "rune" and state["renderer"] == "cpu" and state["revision"] == rev
                  and state["workerBooted"] is True and state["workers"] == state["generation"] == 1
                  and state["hudInert"] is False and state["overlayHidden"] is True and positive(state["nodeCount"]),
                  "recovered worker")
        check(attempt["actions"] == dict(steps=5, complete=True, initialSlider=65, finalSlider=70,
              finalRevision=6, lastHostFrame=last, extraConfirmations=extra,
              returnedBeyondAck=ahead, confirmedGap=gaps), "recovered controls")
        check(attempt["hud"] == dict(opened=True, closedByEscape=True, revision=6, pageFrame=last), "HUD")
        pixels = attempt["pixels"]
        check(pixels["crop"] == [0, 80, 1280, 1600] and min(pixels["uniqueRGB"]) > 1
              and 0 < pixels["changedLumaPixels"] <= 1280 * 1520, "app pixels")


def retry_controls(data, proof):
    cases = [
        (lambda p, a: p["before"].update(inputDigest=data["tools"]["inputDigest"]), "recovery inputs"),
        (lambda p, a: p["failures"][1].update(workers=1), "fault sequence"),
        (lambda p, a: p["telemetry"].update(guidanceBeforeReply=False), "guidance"),
        (lambda p, a: p["attempts"][0].update(page={}), "retry timeout"),
        (lambda p, a: p["attempts"].__setitem__(1, a), "distinct attempts"),
        (lambda p, a: a["page"]["actions"][0].__setitem__(0, 1), "frame order"),
        (lambda p, a: a["after"].update(workerBooted=False), "recovered worker"),
        (lambda p, a: a["actions"].update(finalSlider=65), "recovered controls"),
        (lambda p, a: a["hud"].update(closedByEscape=False), "HUD"),
        (lambda p, a: a["pixels"].update(changedLumaPixels=0), "app pixels"),
    ]
    for change, reason in cases:
        sample = copy.deepcopy(proof)
        change(sample, sample["attempts"][-1])
        try:
            recover(data, sample)
        except ValueError as error:
            check(str(error) == reason, "unexpected retry rejection")
            continue
        raise ValueError(f"accepted {reason}")
    print(len(cases), "recovery negative controls passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reports", type=Path, help="original report root with driver manifests and results")
    parser.add_argument("--archives", type=Path, nargs=2, metavar=("LINUX", "WEB"), help="original tar.gz files")
    parser.add_argument("--startup", type=Path, help="earlier startup/summary.json")
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--retry-reports", type=Path, help="three recovery attempts")
    args = parser.parse_args()
    raw = Path(__file__).with_name("summary.json").read_bytes()
    check(sha256(raw).hexdigest() == SNAPSHOT, "summary SHA-256")
    data = json.loads(raw)
    replay(data)
    raw = Path(__file__).with_name("retry.json").read_bytes()
    check(sha256(raw).hexdigest() == RETRY_SHA, "retry SHA-256")
    proof = json.loads(raw)
    recover(data, proof)
    if args.retry_reports:
        check(recovered_original(args.retry_reports, data) == proof, "original retries")
    print("1 timeout retained, 2 recoveries, 10 complete inputs")
    if args.startup:
        compare_history(data, args.startup)
        print("previous startup snapshot matched, 4 inputs differ, all 3 demo files match")
    if args.reports:
        compare_original(args.reports, data)
        print("original reports, launch failures and Notes matched")
    if args.archives:
        compare_archives(args.archives, data)
        print("13 Linux files, 48 Web files and 37 packaged inputs matched")
    if args.self_test:
        negative_controls(data)
        retry_controls(data, proof)
    print("12 pairs, 120 complete inputs, 1 earlier timeout and 6 launch failures retained")
    print("median ms: first frame / interactive / worker / slider / collections")
    for name in BATCHES:
        trials = data[name]["trials"]
        for label in ("quiet", "load"):
            for phase in PHASES:
                pages = [t[phase] for t in trials if t["label"].startswith(label)]
                values = [median(p[k] for p in pages) for k in ("firstFrameMs", "interactiveMs", "workerBootMs")]
                values.extend(median(p["actions"][i][9] for p in pages) for i in (0, -1))
                print(name, label, phase, *values)
        # This total includes dispatch. The 1,200 ms post-dispatch wait uses a different clock interval.
        latencies = [row[9] for t in trials for phase in PHASES for row in t[phase]["actions"]]
        print(name, "input-to-draw max ms", max(latencies), "over 1200 ms", sum(x > 1200 for x in latencies))


if __name__ == "__main__":
    main()
