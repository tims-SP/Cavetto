"""Replay the ordered receipts from this two-host overlap run, without starting either host."""
import json
from pathlib import Path

BRIDGE = ("source", "poll", "preview-inspector", "project/storage", "project/picker",
          "project/inspect-source", "feed/parse", "reload", "queue-cmd")
REJECTED = {**{"bridge/" + route: 403 for route in BRIDGE}, "cavetto.json": 404, "dist/app.debug.js": 404}


def verify(report):
    events = iter(report["events"])
    revision = report["events"][-1]["revision"]

    def take(name, target, **fields):
        row = next(events, None)
        for key, expected in dict(event=name, target=target, **fields).items():
            if not row or type(row.get(key)) is not type(expected) or row[key] != expected:
                raise ValueError(f"Expected {target} {name} with {key}={expected}")
        return row

    def source(host, control="save-note"):
        take("source", host, id=control, revision=revision, reverse=True, file="../src/main.tsx",
             line=31 if control == "note-input" else 33)

    def start(host, stage):
        record = take("started", host, stage=stage, backend="rune", generation=1)
        if host == "native":
            if record["bundle_sha256"] != report["events"][-1]["bundle_sha256"]:
                raise ValueError("Native bundle changed")
            source(host, "note-input")
            source(host)

    def finish(host, stage):
        take("closed", host, stage=stage)
        take("session-cleaned", host, stage=stage)

    def edit(host, prior, step):
        text = f"{host} {step}"
        take("session-input", host, before=prior, value=text, same_host=True,
             screenshot=text.replace(" ", "-") + ".png")
        return text

    take("created", "native")
    for owner, peer in (("web", "native"), ("native", "web")):
        start(owner, owner + "-continuous")
        prior = ""
        for i in range(3):
            stage = f"{peer}-{i}"
            start(peer, stage)
            for host in (owner, peer):
                source(host)
                if host == "web":
                    take("access-control", host, rejected=REJECTED)
            edit(peer, "", f"{i} fresh")
            prior = edit(owner, prior, f"{i} paired")
            take("session-paired", owner, peer=peer, revision=revision, attempt=i, reopened=i > 0)
            finish(peer, stage)
            prior = edit(owner, prior, f"{i} alone")
            take("session-alone", owner, peer=peer, attempt=i)
        finish(owner, owner + "-continuous")
    last = take("sessions-passed", "native")
    if revision != "rev-" + last["bundle_sha256"][:12] or list(events):
        raise ValueError("Unexpected bundle or trailing receipts")


if __name__ == "__main__":
    verify(json.loads(Path(__file__).with_name("summary.json").read_bytes()))
    print("8 host lifetimes, 6 overlaps, 66 denials, 20 source checks, 18 edits")
