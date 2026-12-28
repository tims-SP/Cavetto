"""Recompute fixture identities and check the reduced Reader reports. No host required."""
from copy import deepcopy
from hashlib import sha256
from pathlib import Path
import json


def digest(text):
    return sha256(text.encode("utf-8")).hexdigest()


def same(actual, expected, label):
    if json.dumps(actual, sort_keys=True, allow_nan=False) != json.dumps(expected, sort_keys=True):
        raise ValueError(label)


def check(data):
    # Synthetic fixture texts from run-linux-feeds.py. Rebuild the XML in both orders.
    articles = [
        ("Morning market", "Local honey for sale."),
        ("Spring garden", "New leaves on the trees."),
        ("Summer picnic", "A walk by the river."),
        ("Country roads", "Fresh bread from the farm."),
        ("Autumn harvest", "Fresh apples at the market."),
        ("Winter garden", "Snow covers the garden."),
    ]

    def atom(order):
        body = "".join(f"<entry><id>story-{i}</id><title>{articles[i-1][0]}</title>"
                       f"<content>{articles[i-1][1]}</content></entry>" for i in order)
        return digest("<feed><title>Farm news</title>" + body + "</feed>")

    desk = data["desktop"]
    same(desk["order"], [6, 1, 5, 2, 3, 4], "fixture order")
    same(desk["atom"], [atom(range(1, 7)), atom(desk["order"])], "Atom bytes")
    same(desk["override"], [False, True, False], "session feed")
    same(desk["picker"], ["cancel", "open", "cancel", "open", "open"], "choices")
    text = "\n\n".join(articles[4]) + "\n"
    article = digest(text)
    same(desk["export"], {"bytes": len(text.encode()), "sha256": article}, "RSS export")
    same(desk["references"], dict(live=article, restored=article), "original article")
    board = {"version": 2, "entries": [{"kind": "article", "id": article}]}
    same(desk["board"], digest(json.dumps(board, separators=(",", ":"))), "Board v2")

    resumed = digest("秋天\n\n" + "秋" * 320 + "茶叶采摘\n")
    saved = digest("Autumn\n\nLeaves in the river.\n")
    for backend in ("OPFS", "IndexedDB"):
        reader = data["preview"][backend]
        rev = reader["committed"]
        same(reader, dict(boots=4, clicks=22, choices=7, parseRequests=4, externalRequests=0,
                          committed=rev, resumed=resumed), "Preview")
        if len(rev) != 7 or any(type(v) is not int or v <= 0 for v in rev) or sorted(set(rev)) != rev:
            raise ValueError("selection revisions")
        same(data["packaged"][backend], dict(steps=[20, 11], bytes=29, saved=saved,
             reopened=saved, repeat="conflict"), "offline readback")
        same(data["workspace"][backend], dict(boots=3, checkpoint=dict(source="local", article=2, page=0),
             preservedMalformed=True), "separate workspace")
    same(data["release"]["opfsPair"], dict(apps=9, previewReadback=saved), "paired OPFS")
    access = data["connections"]
    yes, no = "Allowed", "Not allowed"
    same(access["collectSave"], {"initial": [yes, yes], "sharing-off": [no, yes],
         "cancelled-review": [no, no], "restarted": [no, no], "sharing-on": [yes, no],
         "both-on": [yes, yes], "reopened": [yes, yes]}, "connection reviews")
    same(access["disabled"], ["save-as", "collect", "save-as", "save-as"], "denials")
    same(access["saved"], access["reopened"], "revoked save")
    same(data["previousUpgrade"]["samePositionClicked"], False, "old coverage")
    same([data["staging"][k] for k in ("firstExit", "staticExit")], [1, 0], "first failure")


def verify():
    raw = Path(__file__).with_name("source.json").read_bytes()
    data = json.loads(raw)
    check(data)
    same(sha256(raw).hexdigest(), "ee4c1c4aeb71463155cd88fb29ba31af1c7ec2aed315fb9928ca756005da784d",
         "projection integrity")
    tests = [
        (("desktop", "references", "restored"), digest("Winter garden\n\nSnow covers the garden.\n")),
        (("desktop", "atom", 1), data["desktop"]["atom"][0]),
        (("desktop", "override", 2), True),
        (("preview", "IndexedDB", "committed", 1), data["preview"]["IndexedDB"]["committed"][0]),
        (("preview", "OPFS", "externalRequests"), 1),
        (("packaged", "OPFS", "reopened"), data["desktop"]["export"]["sha256"]),
        (("connections", "collectSave", "restarted", 0), "Allowed"),
        (("previousUpgrade", "samePositionClicked"), True),
        (("staging", "firstExit"), 0),
    ]
    for path, replacement in tests:
        changed = deepcopy(data)
        target = changed
        for key in path[:-1]:
            target = target[key]
        target[path[-1]] = replacement
        try:
            check(changed)
        except ValueError:
            continue
        raise RuntimeError(f"Uncaught mutation {path}")
    print(f"Reader summary OK. Rejected {len(tests)} mutations.")


if __name__ == "__main__":
    verify()
