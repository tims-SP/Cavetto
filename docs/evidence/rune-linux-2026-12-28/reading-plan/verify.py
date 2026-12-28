"""Check the archived reading plan. Reads files only. Does not launch the SDK."""

import argparse
import copy
import hashlib
import json
from pathlib import Path
import re
import tarfile

from PIL import Image


ROOT = Path(__file__).resolve().parent
STAGES = ("104", "116", "rhythm", "cancel", "picker", "4", "december")
# Origin of a 960 × 680 region in the original window / page.
ORIGINS = {"native": (0, 0), "web": (80, 40)}
FILES = [f"{host}-{stage}.png" for host in ORIGINS for stage in STAGES]
INK = (130, 157, 137)
SDK = "824d51e44a716e7d9bb9bd2434b10bec962a41d3fe400bc8014b54efa3f3958f"
REFERENCE = "c6c458dabe2e51cf5182372adcb4817532ad9678037c67e51ae07cb8e4659d0a"
README = "packages/cavetto-sdk/README.md"


class Mismatch(Exception):
    pass


def check(condition, reason):
    if not condition:
        raise Mismatch(reason)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def load():
    hashes = {name: sha((ROOT / name).read_bytes()) for name in FILES}
    check(sha(canonical(hashes)) == "bb2437f7bb9aa87f7894e4541198638f82687ba09bf1b8a9af10f72b045c6683",
          "original frame identities")
    for name in ("README.md", "summary.json", "verify.py"):
        hashes[name] = sha((ROOT / name).read_bytes())
    expected = sorted(f"{h}  {name}" for name, h in hashes.items())
    check(sorted((ROOT / "SHA256SUMS").read_text().splitlines()) == expected, "file checksums")
    return json.loads((ROOT / "summary.json").read_text(encoding="utf-8"))


def guide(readme, report):
    check(sha(readme) == report["changes"][README], "guide README")
    samples = [s + "\n" for s in re.findall(r"~~~tsx\n(.*?)\n~~~", readme.decode(), re.S)
               if 'id="daily-pages"' in s]
    check(len(samples) == 1 and sha(samples[0].encode()) == report["build"]["source_sha256"], "guide TSX")
    for event in report["hosts"]["native"]["events"][:3]:
        needle = f'id="{event["id"]}"'
        lines = [n for n, text in enumerate(samples[0].splitlines(), 1) if needle in text]
        check(lines == [event["line"]], "TSX declaration")


def package(path, report, *, reference=False):
    # Only read a pre-identified archive. Never extract or run it.
    expected = REFERENCE if reference else SDK
    check(path.stat().st_size == (272165 if reference else 272873)
          and sha(path.read_bytes()) == expected, "archive identity")
    files = {}
    with tarfile.open(path, "r:gz") as archive:
        for item in archive:
            check(item.isfile() and item.name not in files, "package entry")
            files[item.name] = archive.extractfile(item).read()
    readme = files.pop("package/README.md")
    check(len(files) == 36 and sum(k.endswith(".d.ts") for k in files) == 21, "SDK file count")
    common = {k: sha(data) for k, data in files.items()}
    check(sha(canonical(common)) == report["sdk"]["common_files"], "shared SDK files")
    if reference:
        check(sha(readme) != report["changes"][README], "reference guide")
    else:
        guide(readme, report)


def heights(total):
    # Nearest integer. A fifth never lands on a half-integer.
    return [(total * i + 2) // 5 for i in range(1, 6)]


def receipts(data):
    sdk, build, result = data["sdk"], data["build"], data["result"]
    check(sdk["current"] == SDK and sdk["reference"] == REFERENCE, "SDK version")
    check(build["control"] == "daily-pages" and result["event"] == "same-project-passed"
          and all(build[k] == result[k] for k in ("source_sha256", "release_sha256")), "shared project")
    debug = result["bundle_sha256"]
    hosts = data["hosts"]
    native, web = hosts["native"]["start"], hosts["web"]["start"]
    check(native["bundle_sha256"] == debug and native["backend"] == web["backend"] == "rune"
          and native["engine"] == web["proof"]["engine"] == result["engine"] == "JavaScript-C153.9.0"
          and native["execution_mode"] == "native-window" and web["renderer"] == "cpu", "host evidence")
    for host, (dx, dy) in ORIGINS.items():
        def chart(total, stage):
            return dict(event="chart", total=total, heights=heights(total), capture=f"{host}-{stage}.png")

        def point(index, total, clicked):
            return dict(event="chart-point", index=index, value=heights(total)[index - 1], clicked=clicked)

        expected = [
            dict(event="source", id=key, revision="rev-" + debug[:12], line=line, reverse=True)
            for key, line in (("daily-pages", 37), ("choose-date", 28), ("reading-month", 30))
        ]
        expected.extend([
            chart(26 * 4, "104"), chart(29 * 4, "116"),
            dict(event="leap-day", skipped_disabled=True, keyboard=True),
            point(1, 116, True), point(3, 116, True),
            dict(event="chart-canvas", opened=[214 + dx, 552 + dy], closed=[366 + dx, 480 + dy],
                 capture=f"{host}-rhythm.png", curve_samples=5, text_columns=59 if host == "native" else 60),
            chart(29 * 4, "cancel"), point(3, 116, False),
            chart(1 * 4, "4"), point(3, 4, False),
            chart(1 * 4, "december"), point(3, 4, False),
            dict(event="dates-passed", cancellation=True, focus_restored=True, year_boundary=True),
        ])
        check(canonical(hosts[host]["events"]) == canonical(expected), "ordered receipts")
    check(sha(canonical(data)) == "adbd81a775aa963c66f7875e6a2e15f707f4ffbec757a769dd0f1d7ea93b832d",
          "archived metadata")


def near(rgb, expected=INK, tolerance=1):
    return all(abs(a - b) <= tolerance for a, b in zip(rgb, expected))


def bars(pixel, total):
    def column(x):
        return [y for y in range(160) if near(pixel((x, y)), tolerance=2)]

    for i, height in enumerate(heights(total)):
        center = 25 + 38 * i
        for x in (center - 7, center, center + 7):
            check(column(x) == list(range(130 - height, 130)), "painted height")
        if i < 4:
            check(not column(center + 19), "gap")


def rhythm(pixel, count):
    check(near(pixel((206, 60)), (27, 28, 26)) and
          all(near(pixel((x, 68)), (68, 71, 65)) for x in range(24, 331, 10)), "panel and line")

    def curve(x, y):
        check(any(near(pixel((round(x) + dx, round(y) + dy)))
                  for dx in range(-1, 2) for dy in range(-2, 3)), "curve")

    for x, y in ((48, 40), (230, 50), (260, 52), (298, 37), (332, 24)):
        curve(x, y)
    # Independent samples along both quadratic segments and their final straight segment.
    for n in range(1, 16):
        t = n / 16
        u = 1 - t
        curve(18*u*u + 160*u*t + 140*t*t, 60*u*u + 28*u*t + 14*t*t)
        curve(140*u*u + 400*u*t + 260*t*t, 14*u*u + 104*u*t + 52*t*t)
        curve(260 + 76*t, 52 - 30*t)
    check(all(min(pixel((x, y))) < 158 for x in range(22, 206) for y in range(8, 38)), "text above curve")
    ink = [x for x in range(66, 178) if any(min(pixel((x, y))) >= 158 for y in range(44, 64))]
    check(len(ink) == count and count >= 45, "caption columns")


def frames(host):
    dx, dy = ORIGINS[host]
    images = {}
    for stage in STAGES:
        with Image.open(ROOT / f"{host}-{stage}.png") as image:
            check(image.size == (960 + 2 * dx, 680 + dy), "viewport")
            images[stage] = image.convert("RGB").crop((dx, dy, dx + 960, dy + 680))
    return images


def visuals(host, images, canvas):
    for stage, total in (("104", 104), ("116", 116), ("rhythm", 116), ("cancel", 116), ("4", 4), ("december", 4)):
        image = images[stage]
        bars(image.crop((189, 432, 391, 592)).getpixel, total)
        panel = image.crop((444, 89, 804, 179))
        if stage == "rhythm":
            rhythm(panel.getpixel, canvas["text_columns"])
        else:
            check(panel.getcolors(1) == [(360 * 90, (244, 241, 234))], "collapsed panel")
    dx, dy = ORIGINS[host]
    for key, stage in (("opened", "116"), ("closed", "rhythm")):
        x, y = canvas[key]
        check(near(images[stage].getpixel((x - dx, y - dy))), "clicked pixel")

    def patch(stage, box):
        return images[stage].crop(box).tobytes()

    # Feb 26, Feb 29 and Mar 1 each occupy a different date cell.
    for stage, selected in (("104", 0), ("116", 1), ("rhythm", 1), ("cancel", 1), ("4", 2), ("december", None)):
        for i, pos in enumerate(((166, 324), (275, 325), (310, 188))):
            color = (78, 107, 86) if selected == i else (250, 248, 243)
            check(images[stage].getpixel(pos) == color, "selected date")
    heading = (252, 133, 328, 157)
    check(patch("picker", (442, 205, 518, 229)) == patch("4", heading)
          and len({patch(s, heading) for s in ("cancel", "4", "december")}) == 3, "calendar heading")
    for rect in ((156, 77, 424, 114), (187, 625, 268, 644)):
        check(patch("rhythm", rect) == patch("cancel", rect) != patch("4", rect)
              and patch("4", rect) == patch("december", rect), "retained date and point")
    button = (444, 16, 804, 52)
    check(patch("116", button) == patch("cancel", button) != patch("rhythm", button), "toggle label")


def self_test(data):
    rejected = 0

    def reject(reason, fn, *args):
        nonlocal rejected
        try:
            fn(*args)
        except Mismatch as error:
            check(str(error) == reason, "unexpected control failure")
            rejected += 1
        else:
            raise Mismatch("invalid control accepted")

    for reason, path, value in (
        ("SDK version", ("sdk", "current"), REFERENCE),
        ("shared project", ("build", "source_sha256"), "0" * 64),
        ("host evidence", ("hosts", "native", "start", "bundle_sha256"), "1" * 64),
        ("ordered receipts", ("hosts", "web", "events", 0, "revision"), "rev-deadbeef0000"),
        ("ordered receipts", ("hosts", "web", "events", 8, "opened"), [214, 552]),
        ("ordered receipts", ("hosts", "native", "events", 8, "closed"), [214, 552]),
        ("ordered receipts", ("hosts", "native", "events", 10, "clicked"), True),
        ("ordered receipts", ("hosts", "web", "events", 12, "value"), 70),
        ("ordered receipts", ("hosts", "web", "events", 15, "year_boundary"), False),
    ):
        bad = copy.deepcopy(data)
        row = bad
        for key in path[:-1]:
            row = row[key]
        row[path[-1]] = value
        reject(reason, receipts, bad)

    images = frames("web")
    canvas = data["hosts"]["web"]["events"][8]
    for stage, wrong, reason in (
        ("116", "104", "painted height"),
        ("cancel", "rhythm", "collapsed panel"),
        ("december", "4", "selected date"),
        ("picker", "cancel", "calendar heading"),
    ):
        reject(reason, visuals, "web", {**images, stage: images[wrong]}, canvas)
    reject("clicked pixel", visuals, "web", images, dict(canvas, opened=[294, 552]))
    # Substitute individual sample readings in memory, never rewrite the PNGs.
    bar = images["4"].crop((189, 432, 391, 592)).getpixel
    reject("painted height", bars, lambda p: (0, 0, 0) if p == (25, 129) else bar(p), 4)
    reject("gap", bars, lambda p: INK if p == (44, 129) else bar(p), 4)
    pixel = images["rhythm"].crop((444, 89, 804, 179)).getpixel
    reject("curve", rhythm, lambda p: (27, 28, 26) if 98 <= p[0] <= 124 and p[1] < 38 else pixel(p), 60)
    reject("caption columns", rhythm,
           lambda p: (27, 28, 26) if 66 <= p[0] < 178 and 44 <= p[1] < 64 else pixel(p), 60)
    print(f"Rejected {rejected} invalid controls")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, help="current reading plan SDK tarball")
    parser.add_argument("--reference", type=Path, help="optional earlier SDK tarball for comparison")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.reference and not args.sdk:
        parser.error("--reference requires --sdk")
    report = load()
    receipts(report)
    for host in ORIGINS:
        visuals(host, frames(host), report["hosts"][host]["events"][8])
    print("Checked two hosts, ordered receipts and 14 original captures")
    if args.sdk:
        package(args.sdk, report)
        print("Verified reading plan SDK, TSX and source locations")
        if args.reference:
            package(args.reference, report, reference=True)
            print("Verified reference and 36 shared files including 21 type declarations")
    else:
        print("SDK archives not supplied")
    if args.self_test:
        self_test(report)


if __name__ == "__main__":
    try:
        main()
    except Mismatch as error:
        raise SystemExit(f"Verification failed on {error}") from None
    except (OSError, ValueError, KeyError, TypeError, IndexError, tarfile.TarError):
        raise SystemExit("Missing or invalid evidence") from None
