"""Recheck candidate identity, paired artifacts, packaged binaries and startup receipts."""

import sys, json, zipfile, hashlib, subprocess as sp, sqlite3
from pathlib import Path
from dispatch import git, BASE, wd, here, out, valid_review

sys.path.insert(0, str(wd))
from tools.verify_remount import check_remount, verify_remount_pair


def check(cond, msg):
    if not cond:
        raise RuntimeError(msg)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def replay(tag):
    folder = out / tag
    check(folder.resolve().parent == out, "unexpected report path")
    rev = (folder / "revision.txt").read_text().strip()
    summary = {"base": BASE, "revision": rev, "reviews": {}, "startup": {}, "remount": {}}
    for key, repo in [("product", wd), ("governance", here / "gov")]:
        head = git(repo, "rev-parse", "HEAD")
        check(not git(repo, "status", "--porcelain"), "dirty " + key)
        if key == "product":
            check(head == rev, "different release")
        receipt = out / (key + "-" + head[:10]) / "review.json"
        data = json.loads(receipt.read_text())
        diff = sp.check_output(["git", "diff", BASE, head], cwd=repo)
        check(
            data["base"] == BASE and data["sha"] == head and data["sha256"] == sha(diff), key + " identity"
        )
        check(
            valid_review(data["opinion"], data["findings"]) and data["opinion"]["verdict"] == "pass",
            key + " review",
        )
        summary["reviews"][key] = head
    with sqlite3.connect(f"file:{folder}/flow.sqlite?mode=ro", uri=True) as db:
        states = dict(db.execute("select id,state from jobs"))
    check(
        set(states)
        == {"stage", "idle", "busy", "native-kit", "recover", "remount-linux", "remount-web", "evidence"}
        and set(states.values()) == {"done"},
        "unfinished work",
    )
    hashes = {
        Path(name).name: digest
        for digest, name in (l.split() for l in (folder / "checksums").read_text().splitlines())
    }
    inputs = None
    modes = {name: folder / name for name in ("idle", "busy")}
    if tag == "release-1":
        for name in ("idle-2", "busy-2", "idle-3", "busy-3"):
            modes[name] = out / "pairs" / name
    for mode, src in modes.items():
        proof = json.loads((src / "report.json").read_text())
        if not inputs:
            inputs = proof["inputs"]
        check(
            proof["inputs"] == inputs
            and all(
                inputs[name] == hashes[name]
                for name in (
                    "cavetto-dev",
                    "cavetto-web-bridge",
                    "uikit-showcase.debug.js",
                    "cavetto-web-runtime.js",
                    "cavetto_spidermonkey.wasm",
                    "cavetto_rune_web_host_bg.wasm",
                )
            ),
            mode + " inputs",
        )
        for phase in ("cold", "warm"):
            p = proof[phase]
            actions = p["actions"]
            check(
                [a["target"] for a in actions]
                == [
                    "showcase-slider-inc",
                    "showcase-input",
                    "showcase-checkbox",
                    "showcase-switch",
                    "tab-collections-btn",
                ],
                mode + " input order",
            )
            check(
                len(set(a["frameId"] for a in actions)) == 5
                and all(
                    a["frameReceipt"]["status"] == "complete"
                    and a["frameId"] == a["frameReceipt"]["frame_id"]
                    for a in actions
                ),
                mode + " receipts",
            )
            summary["startup"][mode + "-" + phase] = {
                "interactiveMs": p["firstInteractiveMs"],
                "actionCliMs": [a["cliMs"] for a in actions],
            }
    from statistics import median

    summary["mediansMs"] = {}
    for mode in ("idle", "busy"):
        for phase in ("cold", "warm"):
            samples = [
                row
                for key, row in summary["startup"].items()
                if key.startswith(mode) and key.endswith(phase)
            ]
            summary["mediansMs"][mode + "-" + phase] = {
                "n": len(samples),
                "interactive": median(row["interactiveMs"] for row in samples),
                "firstInputCli": median(row["actionCliMs"][0] for row in samples),
                "collectionCli": median(row["actionCliMs"][-1] for row in samples),
            }
    both = {}
    for name in ("web", "linux"):
        with zipfile.ZipFile(folder / (name + ".zip")) as archive:
            row = check_remount(archive, name)
            check(row["bundle_sha256"] == inputs["uikit-showcase.debug.js"], name + " different bundle")
            both[name] = {"remount": row}
            summary["remount"][name] = row
        kit = folder / ("kit-" + name)
        for exe in ["cavetto-dev-host", "cavetto-dev"] if name == "linux" else ["cavetto-web-bridge"]:
            check(sha((kit / exe).read_bytes()) == hashes[exe], exe)
        check(
            sha((kit / "dist/uikit-showcase.debug.js").read_bytes()) == inputs["uikit-showcase.debug.js"],
            name + " kit",
        )
    verify_remount_pair(both)
    for rel in ("platforms/web/cavetto-web-runtime.js", "platforms/web/cavetto-web-runtime.html"):
        check(sha((folder / "kit-web" / rel).read_bytes()) == sha((wd / rel).read_bytes()), rel)
    for app in ("solid", "redux", "uikit"):
        check(app + " exit 0" in (folder / "native-kit.log").read_text().splitlines(), app)
    check(
        [
            line.split()[1]
            for line in (folder / "fault.log").read_text().splitlines()
            if line.startswith("recovered ")
        ]
        == ["offline", "js", "wasm", "engine", "worker"],
        "recovery",
    )
    if tag == "release-1":
        from validate_trace import check_archive

        rows = [json.loads(l) for l in (out / "observed.jsonl").read_text().splitlines()]
        last = rows[-1]
        stats = last["stats"]
        check(
            [t["seq"] for row in rows for t in row["events"]]
            == list(range(1, stats["total_emitted"] + 1)),
            "missing events in rerun",
        )
        check(
            last["clock"] == "deterministic_test"
            and last["sessions"] == 1
            and last["drops"] == stats["dropped_events"] > 0,
            "ambiguous failure",
        )
        check(
            "Missing or duplicated controlled transition" in (out / "observed.log").read_text(),
            "strict probe changed",
        )
        summary["strict48"] = dict(status="failed", round=len(rows), **stats)
        wall = (out / "wall.log").read_text().splitlines()
        check(
            [l for l in wall if l.startswith("recovered ")]
            == ["recovered js-hang", "recovered wasm-hang"],
            "stalled resource retry",
        )
        summary["wallSeconds"] = [float(l.split()[1]) for l in wall if l.startswith("elapsed ")]
        for n in (100, 512):
            summary["diagnostic" + str(n)] = check_archive(out / f"continuity-{n}", n)
    return summary


if __name__ == "__main__":
    print(json.dumps(replay(sys.argv[1]), ensure_ascii=False, indent=2))
