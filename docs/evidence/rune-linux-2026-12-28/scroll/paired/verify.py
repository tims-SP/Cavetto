"""Recheck the fixed Linux and Chromium scroll observations without a running host."""

import argparse
import copy
import hashlib
import json
import math
from pathlib import Path
import re

from PIL import Image, ImageChops


ROOT = Path(__file__).resolve().parent
BACKENDS = {"cpu": "SoftwareCpu", "gpu": "SoftwareGpu"}
OFFSET = [0, 32, 0, 0, 32]


class Mismatch(Exception):
    pass


def check(ok, reason):
    if not ok:
        raise Mismatch(reason)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def frame(name, web=False):
    match = re.fullmatch(("web-" if web else "") + r"frame-([1-9][0-9]*)", name)
    check(match, "frame identity")
    return int(match[1])


def check_views(page, web, previous, *, nested=True):
    f = page["frames"]
    check(len(f) == 5 and all(type(n) is int and n > 0 for n in f)
          and f[0] < f[1] < f[2] <= f[3] < f[4], "paint order")
    offset = page["offset"] if web else 0
    check(type(offset) is int and offset >= 0 and f[0] + offset > previous
          and (not web or (offset == 0 if not previous else offset >= previous)), "reload offset")
    up, edge, down = page["receipts"]
    check(edge == "NODE_NOT_ACTIONABLE", "boundary rejection")
    for before, reply, after in ((f[1], up, f[2]), (f[3], down, f[4])):
        check(before + offset < frame(reply, web) <= after + offset, "receipt outside painted interval")
    delta = OFFSET if nested else [0, 133.5, 0, 0, 133.5]
    if web:
        check(page["scroll"] == delta, "painted offsets")
    origin = (507.5 if web else 467.5) if nested else 309.125
    check(page["y"] == [origin - y for y in delta], "content direction")
    if nested:
        check(page["first"] == [y == 0 for y in delta] and page["last"] == [y > 0 for y in delta],
              "visible rows")
        check(len(page["ms"]) == 4 and all(type(v) in (int, float) and math.isfinite(v)
              and v > 0 and (v <= 5000 if web else v < 5000) for v in page["ms"]), "five-second budget")
    return offset + f[-1]


def receipts(report):
    for key in ("cpu", "gpu", "web"):
        web = key == "web"
        r = report["nested"][key]
        dx, dy = (320, 40) if web else (0, 0)
        check(r["inner"] == [200, 420.5 + dy, 730 + dx, 56] and r["node"] == 290
              and r["revision"] == 2, "inner viewport")
        check(r["parent"] == [14, 131.5 + dy, 932 + dx, 776.5 if web else 496.5]
              and r["anchorY"] == 376.25 + dy and r["parentNode"] == 6, "outer viewport")
        if web:
            check(r["routed"] == "showcase-scrollarea" and r["parentScroll"] == [0, 0], "nested routing")
        else:
            check(r["tier"] == BACKENDS[key] and r["point"] == [201, 448.5], "renderer or point")
            check(r["top"] == [[421, 17], [444, 17.5], None]
                  and r["bottom"] == [None, [421, 8.5], [459, 17.5]], "clipped endpoint")
        check(len(r["pages"]) == 3, "reload count")
        end = 0
        for index, page in enumerate(r["pages"]):
            check(page["generation"] == (1 if web else index + 1), "generation")
            end = check_views(page, web, end)

    outer = report["outer"]
    w = outer["web"]
    check(w["routed"] == "showcase-scroll-body" and w["node"] == 6
          and w["inner"] == report["nested"]["web"]["parent"], "outer routing")
    check_views(w["pages"][0], True, 0, nested=False)
    for key, tier in BACKENDS.items():
        case = outer[key]
        start, rolled, back = case["screenshots"]
        forward, returned = map(frame, case["frames"])
        first, last = case["observed"]
        check(case["tier"] == tier and case["y"] == [459, 344, 459] and start == back != rolled
              and forward <= first < returned <= last, "outer return")
    bench = report["bench"]
    check(bench["mode"] == "matched_workload_step" and bench["steps"] == 30
          and bench["matched_op_count"] == 90 and bench["dropped_or_overwritten"] == 0, "Solid control")
    fixed = json.dumps(report, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()
    check(sha(fixed) == "44762dccecc86316c6829c05f64f4d203d3bdeb0a640933b1318f1dc2d701a51", "record identity")


def displacement(start, end):
    check(ImageChops.difference(start, end).getbbox() == (200, 421, 279, 477), "area outside rows")
    # Ignore the rounded top edge. Search for the unique match of the 23-row overlap.
    stripe = end.crop((203, 421, 331, 444)).tobytes()
    matches = [n for n in range(34) if start.crop((203, 421+n, 331, 444+n)).tobytes() == stripe]
    check(matches == [32], "pixel displacement")


def images(report):
    pairs = {}
    for key in BACKENDS:
        pair = []
        for state in ("start", "end"):
            record = report["nested"][key][state]
            path = ROOT / f"{key}-{state}.png"
            check(sha(path.read_bytes()) == record["png"], "screenshot checksum")
            with Image.open(path) as png:
                check(png.size == (960, 680), "image bounds")
                image = png.convert("RGB")
            check(sha(image.crop((203, 420, 331, 476)).tobytes()) == record["rowPixels"], "row pixels")
            pair.append(image)
        displacement(*pair)
        pairs[key] = pair
    for state in ("start", "end"):
        check(report["nested"]["cpu"][state]["rowPixels"] == report["nested"]["gpu"][state]["rowPixels"],
              "cross-renderer row pixels")
    return pairs


def self_test(data, pairs):
    count = 0

    def reject(reason, fn, *args):
        nonlocal count
        try:
            fn(*args)
        except Mismatch as exc:
            check(str(exc) == reason, "unexpected negative control result")
            count += 1
        else:
            raise Mismatch("invalid control accepted")

    for reason, fields, value in (
        ("renderer or point", ("gpu", "point"), [201, 488.5]),
        ("outer viewport", ("cpu", "anchorY"), 375.25),
        ("clipped endpoint", ("cpu", "bottom", 2, 0), 458),
        ("nested routing", ("web", "routed"), "showcase-scroll-body"),
        ("nested routing", ("web", "parentScroll"), [0, 32]),
        ("reload count", ("cpu", "pages"), data["nested"]["cpu"]["pages"][:2]),
        ("generation", ("gpu", "pages", 2, "generation"), 2),
        ("paint order", ("gpu", "pages", 2, "frames", 4), 68),
        ("reload offset", ("web", "pages", 1, "offset"), 37),
        ("receipt outside painted interval", ("web", "pages", 1, "receipts", 0), "web-frame-24"),
        ("receipt outside painted interval", ("cpu", "pages", 0, "receipts", 2), "frame-31"),
        ("boundary rejection", ("web", "pages", 0, "receipts", 1), "HOST_ACTION_RESULT_UNKNOWN"),
        ("content direction", ("cpu", "pages", 2, "y", 3), 435.5),
        ("painted offsets", ("web", "pages", 0, "scroll", 4), 31),
        ("visible rows", ("gpu", "pages", 1, "last", 4), False),
        ("five-second budget", ("cpu", "pages", 1, "ms", 0), 5000),
        ("five-second budget", ("web", "pages", 2, "ms", 2), 5000.001),
        ("five-second budget", ("gpu", "pages", 2, "ms", 3), math.nan),
    ):
        bad = copy.deepcopy(data)
        obj = bad["nested"]
        for k in fields[:-1]:
            obj = obj[k]
        obj[fields[-1]] = value
        reject(reason, receipts, bad)
    bad = copy.deepcopy(data)
    bad["outer"]["cpu"]["y"][-1] = 344
    reject("outer return", receipts, bad)
    start, end = pairs["cpu"]
    reject("area outside rows", displacement, start, start)
    reject("pixel displacement", displacement, end, start)
    print(f"Rejected {count} controls")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    names = ["README.md", "verify.py", "summary.json"] + [
        f"{key}-{state}.png" for key in BACKENDS for state in ("start", "end")]
    expected = [f"{sha((ROOT / name).read_bytes())}  {name}" for name in names]
    check(sorted((ROOT / "SHA256SUMS").read_text().splitlines()) == sorted(expected), "file inventory")
    report = json.loads((ROOT / "summary.json").read_text())
    receipts(report)
    pairs = images(report)
    for key, result in report["nested"].items():
        timings = [v for page in result["pages"] for v in page["ms"]]
        print(f"{key}  {len(timings)} steps  max {max(timings):.3f} ms")
    if args.self_test:
        self_test(report, pairs)


if __name__ == "__main__":
    try:
        main()
    except Mismatch as exc:
        raise SystemExit(f"Mismatch in {exc}") from None
    except (OSError, ValueError, KeyError, IndexError, TypeError):
        raise SystemExit("Missing or malformed record") from None
