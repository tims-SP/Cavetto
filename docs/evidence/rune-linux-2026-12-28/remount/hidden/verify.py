"""Check the two archived SDK runs. No SDK or browser required."""
import argparse
from collections import Counter
from copy import deepcopy
import hashlib
import json
from pathlib import Path


ROOT = Path(__file__).resolve().parent


def require(ok, what):
    if not ok:
        raise SystemExit(f"Mismatch in {what}")


def sha(blob):
    return hashlib.sha256(blob).hexdigest()


def section_roles(members, cached, shown):
    identities = {n for n, _, _ in members}
    require(len(identities) == len(members) and (cached in identities) == shown
            and all((n == cached) == (label == "preview") for n, label, _ in members),
            "section identity")
    roles = Counter((label, tag) for _, label, tag in members)
    expected = [("section", "column"), (None, "row"), ("section-preview", "button"),
                ("section-notes", "button"), ("preview" if shown else None, "label")]
    require(roles == Counter(expected + [(None, "")] * 3), "same-line roles")


def verify(data):
    inputs = data["inputs"]
    require(len(inputs) == 40 and inputs["cavetto-sdk-0.1.0.tgz"] == data["sdk"]
            and data["sdk"] != data["original"], "SDK inputs")
    preview = {0, 3, 4, 5, 8, 9, 10}
    visible = {0, 1, 5, 6, 10, 11}
    queries, reverse = data["queries"], data["reverse"]
    require(len(queries) == len(reverse) == 13 and len(data["sections"]) == 7, "sample count")
    section = iter(data["sections"])
    cached = queries[0][2]
    menu = set()
    for i, ((name, line, node, ids, reason, owner), rows) in enumerate(zip(queries, reverse)):
        expected = ("preview", 26, 0) if i in preview else ("picker-option-page", 21, 5)
        require([name, line] == list(expected[:2]) and owner == (expected[2] if i in visible else None),
                "project owner")
        require(len({n for n, _, _ in rows}) == len(rows)
                and [n for n, label, _ in rows if label == name] == ids, "reverse lookup")
        if i in visible:
            require(type(node) is int and node > 0 and ids == [node] and reason is None, "visible owner")
        else:
            old = cached if i in preview else queries[i - 1][2]
            require(node is None and not ids and reason == "NODE_NOT_FOUND"
                    and all(n != old for n, _, _ in rows), "retired owner")
        if i in preview:
            require(node in (cached, None), "cached preview")
            section_roles(rows, cached, node is not None)
            section_roles(next(section), cached, node is not None)
        elif node:
            menu.add(node)
    require(len(menu) == 3, "reopened options")
    require(data["hidden"] == [[1, "zoom-inc", cached, [1, 1.1, 1.1], [20, 22]],
                               [2, "zoom-dec", cached, [1.1, 1, 1], [22, 20]]], "hidden zoom")

    for host in ("native", "web"):
        a, b, c, d = [data["roi"][f"{host}-{s}.png"] for s in ("hidden-1", "zoomed", "hidden-2", "restored")]
        require(a[0][0] == b[0][0] != c[0][0] == d[0][0] and a[0][1:] == c[0][1:], "slider and notes")
        require(b[0][1] == d[0][1] != a[0][1] and b[0][2] != d[0][2]
                and b[1][2] - b[1][0] == 68 and d[1][2] - d[1][0] == 62, "restored text")
    for name in ("web-hidden-1.png", "native-zoomed.png"):
        require(sha((ROOT / name).read_bytes()) == data["sources"]["screens"][name], "screenshot")
    canonical = json.dumps(data, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()
    require(sha(canonical) == "d148846a2025e3f4365b373dc7b9a16e2c9de2a2591aaa9a03191128217f6a2b", "archive")


def self_test(data):
    controls = [
        ("SDK inputs", ("inputs", "cavetto-sdk-0.1.0.tgz"), data["original"]),
        ("project owner", ("queries", 5, 5), 1),
        ("retired owner", ("reverse", 3, 0, 0), data["queries"][0][2]),
        ("section identity", ("sections", 1), data["sections"][0]),
        ("same-line roles", ("sections", 2, 0, 2), "button"),
        ("hidden zoom", ("hidden", 0, 3, 2), 1),
        ("hidden zoom", ("hidden", 1, 4, 1), 22),
        ("slider and notes", ("roi", "web-hidden-1.png"), data["roi"]["web-hidden-2.png"]),
        ("restored text", ("roi", "native-restored.png", 1), data["roi"]["native-zoomed.png"][1]),
        ("screenshot", ("sources", "screens", "web-hidden-1.png"), data["sources"]["screens"]["web-zoomed.png"]),
    ]
    for reason, path, value in controls:
        copy = deepcopy(data)
        item = copy
        for part in path[:-1]:
            item = item[part]
        item[path[-1]] = value
        try:
            verify(copy)
        except SystemExit as exc:
            require(str(exc) == f"Mismatch in {reason}", "control diagnosis")
        else:
            raise SystemExit(f"Accepted invalid {reason}")
    # An anonymous sibling may have a fresh ID while keeping its role.
    siblings = deepcopy(data["sections"][0])
    siblings[1][0] = 999
    section_roles(siblings, data["queries"][0][2], True)
    print(f"Accepted a fresh anonymous ID and rejected {len(controls)} controls")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    data = json.loads((ROOT / "observations.json").read_text())
    verify(data)
    print("Checked the common 13 queries, 7 section snapshots and 2 zoom changes per host and run")
    if args.self_test:
        self_test(data)
