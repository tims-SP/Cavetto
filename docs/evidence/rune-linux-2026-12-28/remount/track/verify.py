"""Read the archived fixture, samples and captures locally. Never start a host."""
import argparse
from hashlib import file_digest, sha256
import json
from pathlib import Path

from PIL import Image

PIN = "27ef78f7d454a7f7870138f5733d86b1bd30ad7d7ad18cb195175dc3b40c3d93"
ROOT = Path(__file__).resolve().parent
STAGES = ("old", "removed", "handoff", "new")
OLD = ["fresh-old", "reuse-enter"]
ENTER = ["fresh-enter", "reuse-enter"]
PEER = "peer-hold"
STEP = 32
FIRST = 300 * STEP // 128
LAST = 24 + (300 - 24) * STEP // 128


def check(condition, why):
    if not condition:
        raise ValueError(why)


def verify_file(path, expected):
    with path.open("rb") as stream:
        check(file_digest(stream, "sha256").hexdigest() == expected, path.name + " digest mismatch")


def check_motion(samples, trace):
    expected = [
        ("old", 2, 1, ["A", "B"], "running", OLD, FIRST),
        ("removed", 3, 1, [None, None], None, [None, None], None),
        ("handoff", 4, 1, ["D", "E"], "remounted", ENTER, 24),
        ("new", 4, 2, ["D", "E"], "remounted", ENTER, LAST),
    ]
    for sample, (stage, rev, frame, owners, source, tracks, x) in zip(samples, expected, strict=True):
        check(sample == dict(stage=stage, scene=rev, motion=frame, owners=owners + ["C"],
                             source=[source, source, "peer"], winners=tracks + [PEER],
                             left=[x, x, FIRST]), "wrong ownership or position at " + stage)

    default = "retarget_preserve_velocity"
    events = []
    for frame, action, tracks, value, policy in [
        (0, "started", OLD + [PEER], 0, default),
        (1, "sampled", sorted(OLD + [PEER]), FIRST, None),
        (1, "cancelled", OLD, FIRST, None),
        (1, "started", ["fresh-base", "reuse-base"], 24, default),
        (1, "started", ENTER, 24, "cancel"),
        (2, "sampled", ENTER, LAST, None),
    ]:
        for track in tracks:
            events.append([len(events) + 1, frame, frame * STEP * 1000, "track_" + action,
                           track, value, policy])
    check(trace == events, "incomplete or reordered Left trace")


def check_lanes(image, inset, sample):
    # Compare all four channels at every pixel, including the removed rectangles.
    background = bytes.fromhex("e2e8f0ff")
    empty = background * 348
    marker = "0f766eff" if sample["stage"] == "old" else "2563ebff"
    for index, x in enumerate(sample["left"]):
        y = inset + 109 + index * 72
        pixels = image.crop((16, y, 364, y + 40)).tobytes()
        center = empty
        if x is not None:
            color = bytes.fromhex("b45309ff" if index == 2 else marker)
            center = background * x + color * 20 + background * (328 - x)
        check(pixels == empty * 8 + center * 24 + empty * 8,
              f"{sample['stage']} lane {index + 1} differs from its expected rectangle")


def check_host(target, run, samples, count):
    web = target == "web"
    width, inset = (1120, 40) if web else (960, 0)
    check(run["capture"] == ("canvas_readback" if web else "window_frame")
          and run["viewport"] == [0, inset, width, 680]
          and (not web or run["hud"] == [0, 0, width, inset]), "capture source or inset changed")
    check(run["emitted"] == count and run["dropped"] == 0, "lost events")
    start, remove, remount = run["host_input"]
    old, removed, handoff, new = run["drawn"]
    check([start[:2], remove[:2], remount[:2]] == [["start", 2], ["remove", 3], ["remount", 4]]
          and 0 < start[2] < old < remove[2] == removed < remount[2] == handoff < new,
          "unexpected Scene or draw order")
    for stage, sample in zip(STAGES, samples, strict=True):
        path = ROOT / target / (stage + ".png")
        verify_file(path, run["png_sha256"][stage])
        with Image.open(path) as image:
            check(image.mode == "RGBA" and image.size == (width, 680 + inset), "wrong raster")
            check_lanes(image, inset, sample)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kit", type=Path, help="also hash the original DevKit tar.gz")
    parser.add_argument("--project", type=Path, help="also hash the original project and debug build")
    args = parser.parse_args()
    path = ROOT / "summary.json"
    verify_file(path, PIN)
    data = json.loads(path.read_text(encoding="utf-8"))
    app = data["build"]["app_sha256"]
    _, example = (ROOT / "README.md").read_bytes().split(b"~~~tsx\n")
    source, _ = example.split(b"~~~\n")
    check(sha256(source).hexdigest() == app["source"], "example differs from the measured source")
    if args.kit:
        verify_file(args.kit, data["build"]["devkit_sha256"])
    if args.project:
        verify_file(args.project / "src/main.tsx", app["source"])
        verify_file(args.project / "dist/app.debug.js", app["bundle"])
        verify_file(args.project / "dist/app.debug.js.map", app["map"])
    first = data["first"]["web"]
    check(data["first"]["native"]["status"] == "pass"
          and first["status"] == "incomplete" and first["category"] == "Test-code"
          and first["emitted"] == 6 and first["dropped"] == 0
          and first["old_sha256"] == data["web"]["png_sha256"]["old"], "first attempt mismatch")
    check_motion(data["samples"], data["left_trace"])
    for target in ("native", "web"):
        check_host(target, data[target], data["samples"], len(data["left_trace"]))
    print("Verified 8 captures, 24 lane regions and the shared ownership and Motion records.")


if __name__ == "__main__":
    main()
