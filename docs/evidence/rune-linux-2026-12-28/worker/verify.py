"""Recheck the archived numbers offline. No browser, repository or external inputs."""
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
MIB = 1 << 20
FULL = 25 * MIB + 8 * 4
SHELL = MIB + 4
BOOKS = 8 * MIB + 4


def require(test, message):
    if not test:
        raise ValueError(message)


def gestures(case, actions):
    events = case["clicks"]
    require(case["sameGeneration"] is True, "generation changed")
    require([x[0] for x in events] == actions.split(), "unexpected actions")
    revision, frame, rejected = 1, 0, 0
    for key, target, trusted, before, start, after, end in events:
        require(trusted is True and before == revision and start >= frame, "lost input")
        if target is None:
            require(key == "skin-deck" and after is end is None, "denial has a receipt")
            frame = start
            rejected += 1
        else:
            require(after == before + 1 and end > start, "stale state or frame")
            revision, frame = after, end
    require(rejected == 1, "expected one denial")


def counts(case, expected):
    rows = case["stats"]
    require(len(rows) == len(expected), "incomplete observations")
    for row, (initial, prior, closed) in zip(rows, expected):
        peak = FULL + (SHELL if closed else 0)
        require(row == [8, initial, prior, 8 + closed, closed, FULL, peak], "worker turnover")


def verify(data):
    first, full = data["firstProbe"], data["fullReload"]
    require((first["exit"], first["clicks"], first["observed"]) == (1, 2, ""), "first failure")
    require(full["limitsMiB"] == [48, 64] and full["rejected"] == "books", "full limits")
    require(full["reloads"] == [{"ok": False, "http": 200}, {"ok": True, "http": 200}], "reload")
    require(full["originalAtRejection"] and full["generationChanged"], "reload generation")
    require(full["workers"] == [8, 8, 8] and full["retainedFromStart"] == [8, 0], "full turnover")
    peak = 2 * FULL - BOOKS
    require(peak <= 48 * MIB < peak + BOOKS <= 64 * MIB, "Books admission")
    require(full["usage"] == [[FULL, FULL], [FULL, peak], [FULL, 2 * FULL]], "reload peak")
    require([x[2] for x in full["clicks"]] == [2, 3, 4, 2], "two generations")

    deck, conflict = data["deck"], data["writeConflict"]
    require(deck["limitsMiB"] == [26, 27] and deck["rejected"] == "shell-deck", "Deck limits")
    require(FULL + SHELL - 26 * MIB == 36 and FULL + SHELL <= 27 * MIB, "Shell admission")
    gestures(deck, "nav-reader article-next skin-deck article-larger skin-deck "
                   "skin-switch skin-deck article-prev article-next")
    counts(deck, [(8, 8, 0)] * 3 + [(7, 7, n) for n in (1, 2, 3)])
    region = deck["region"]
    require(region["swap1"] == region["swap3"] == region["end"] != region["swap2"], "pixels")

    gestures(conflict, "nav-reader article-next skin-switch skin-deck article-larger "
                       "skin-deck article-prev article-next")
    counts(conflict, [(8, 8, 0), (7, 7, 1), (7, 8, 2), (7, 7, 3)])
    for key in ("absentBeforeSwitch", "matchesProbe", "sameRowsUnderLock",
                "failureRetiredNewborn", "released"):
        require(conflict[key] is True, "OPFS " + key)
    require(conflict["probeError"] == "NoModificationAllowedError", "missing writer control")
    require(conflict["whileHeld"] == conflict["afterAbort"] == {"skin": "rows", "identical": True},
            "changed preference")
    require(conflict["afterRetry"] == {"skin": "deck", "identical": False}, "retry")

    for section in ("modules", "reader"):
        require([r["backend"] for r in data[section]] == ["OPFS", "IndexedDB"], "missing backend")
    for row in data["modules"]:
        require(row["manifestAndSourceMatches"] == 9, "different bundles")
        require(row["lifecycle"] == [[12, 12, 0, 0], [8, 8, 0, 0]], "adapter lifecycle")
        for key in ("staleInputRejected", "missingRouteKeptPreference", "resetCleared", "resetPersisted"):
            require(row[key] is True, key)
    for row in data["reader"]:
        require((row["matchingInputs"], row["inputs"]) == (50, 51), "Reader source")
        require((row["boots"], row["instancesPerBoot"], row["clicks"], row["captures"]) ==
                (4, 8, 22, 6), "Reader coverage")
        require((row["choices"], row["parseRequests"], row["externalRequests"]) == (7, 4, 0),
                "Reader requests")
    require(data["reader"][0]["resumedDigest"] == data["reader"][1]["resumedDigest"], "resume")


def main():
    manifest = (HERE / "SHA256SUMS").read_text(encoding="ascii").splitlines()
    names = ("README.md", "summary.json", "verify.py")
    require(manifest == [sha256((HERE / name).read_bytes()).hexdigest() + "  " + name
                         for name in names], "archive changed")
    data = json.loads((HERE / "summary.json").read_bytes())
    verify(data)
    mutations = [
        ("fullReload", "retainedFromStart", 1, 1),
        ("deck", "clicks", 4, 6, 30),
        ("deck", "stats", 4, 2, 6),
        ("writeConflict", "failureRetiredNewborn", False),
        ("writeConflict", "afterAbort", "skin", "deck"),
        ("modules", 1, "staleInputRejected", False),
        ("reader", 1, "resumedDigest", "changed"),
    ]
    for *path, replacement in mutations:
        item = altered = deepcopy(data)
        for key in path[:-1]:
            item = item[key]
        item[path[-1]] = replacement
        try:
            verify(altered)
        except ValueError:
            continue
        raise ValueError(f"unexpected acceptance {path}")
    print("Verified snapshot and rejected 7 altered samples.")


if __name__ == "__main__":
    main()
