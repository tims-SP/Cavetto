"""Offline verification of this recorded pair. No host, extraction, or network access."""
import argparse
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import re
import tarfile

from PIL import Image, ImageChops, ImageStat

HERE = Path(__file__).resolve().parent
COMMIT = "90ab762247c4db20a98223c317644c412cf88ec1"
APPS = ("settings-solid", "settings-redux", "uikit-showcase")
PACKAGES = {
    "linux": (57452006, "82a1ce18244e98489af7a81d9dc02d9d82bd9e62dc2da46308e304e7e7e2ecc5"),
    "web": (52694155, "1621649994a204e7dfae8267affb75a4f8684bd7d0e0a78ca4df4f56e8386268"),
}
SHARED = {f"dist/{app}.debug.js{suffix}" for app in APPS for suffix in ("", ".manifest.json", ".map")}
PNG = ("linux-solid-before", "linux-solid-after", "linux-redux", "linux-uikit",
       "web-before", "web-miss", "web-pending", "web-after")


class EvidenceMismatch(ValueError):
    """Fixed check name, safe to display without opening untrusted paths."""


def require(condition, label):
    if not condition:
        raise EvidenceMismatch(label)


def sha(stream):
    digest = hashlib.sha256()
    for chunk in iter(lambda: stream.read(1024 * 1024), b""):
        digest.update(chunk)
    return digest.hexdigest()


def digest(path):
    with path.open("rb") as stream:
        return sha(stream)


def listing(files, prefix):
    """Rebuild the original sha256sum listings in name order."""
    text = "".join(f"{files[name]}  {prefix}{name}\n" for name in sorted(files))
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def inventory(data):
    require(data["commit"] == COMMIT, "source revision")
    for key, identity in PACKAGES.items():
        record = data["archives"][key]
        require((record["bytes"], record["sha256"]) == identity, "archive identity")
    linux, web = (data["archives"][k]["members"] for k in ("linux", "web"))
    require(len(linux) == 13 and len(web) == 48, "file counts")
    for files in (linux, web):
        require({k for k in files if k.startswith("dist/")} == SHARED, "application files")
        require(all(re.fullmatch("[0-9a-f]{64}", v) for v in files.values()), "member digest")
    require(all(linux[k] == web[k] for k in SHARED), "bundle, manifest or map differs")
    require(sum(k.startswith("pkg/") for k in web) == 24
            and sum(k.startswith("platforms/web/") for k in web) == 12, "web payload")
    require({"run-interactive.sh", "cavetto-dev-host", "cavetto-dev"} <= linux.keys()
            and {"serve-web.py", "cavetto-web-bridge", "pkg/cavetto_spidermonkey.wasm",
                 "pkg/cavetto_rune_web_host_bg.wasm"} <= web.keys(), "launch files")
    native = data["release_inputs"]
    require(web["cavetto-web-bridge"] == native["cavetto-web-bridge"], "bridge identity")
    require(listing(native, "target/release/") == "e71cc188faacf7fd8139bcabdc2222b72ca7ecfb6185eb61ea7266e624062084",
            "release build inventory")
    require(listing(linux, "./") == "3b1c87e350b27c808045629f38cf90cfec74d4dc0c2b0f0fb22df5b355742ce9",
            "Linux package inventory")
    require(listing(web, "./") == "5c0f9f67ab0035cf38bb42f4ae0633f5fd739e64505a1af886adb33cfee73ab2",
            "Web package inventory")


def archive(path, record):
    """Check the identified tarball first. Read member streams without writing any of them."""
    require(path.is_file() and path.stat().st_size == record["bytes"]
            and digest(path) == record["sha256"], "archive identity")
    files, executable = {}, []
    with tarfile.open(path, "r|gz") as package:
        for item in package:
            if item.isdir():
                continue
            name = item.name.removeprefix("./")
            require(item.isfile() and name in record["members"] and name not in files, "unexpected member")
            if item.mode & 0o111:
                executable.append(name)
            with package.extractfile(item) as stream:
                if name.endswith(".manifest.json"):
                    raw = stream.read()
                    files[name] = hashlib.sha256(raw).hexdigest()
                    metadata = json.loads(raw)
                    js = name.removesuffix(".manifest.json")
                    require(metadata["artifact_id"] == Path(js).name.removesuffix(".debug.js") + ":debug"
                            and metadata["build_profile"] == "debug"
                            and metadata["artifact_digest"] == record["members"][js]
                            and metadata["sourcemap_file"] == Path(js).name + ".map"
                            and metadata["sourcemap_digest"] == record["members"][js + ".map"], "manifest")
                else:
                    files[name] = sha(stream)
    require(files == record["members"] and sorted(executable) == record["executable"], "archive contents")


def check_runs(data):
    runs = data["runs"]
    linux, first, diag, fixed = (runs[k] for k in ("linux", "first", "diagnostic", "corrected"))
    require(linux["utc"] < first["utc"] < diag["utc"] < fixed["utc"], "run order")
    require(linux["probe"] == first["probe"] and len({r["probe"] for r in runs.values()}) == 3,
            "probe identities")
    for run, status in zip((linux, first, diag, fixed), (0, 1, 1, 0)):
        require(type(run["exit"]) is int and run["exit"] == status, "exit status")
    for attempt in (first, diag):
        require(attempt["timeout"] == "web click" and attempt["point"] == [52, 62], "miss")
    for attempt in (diag, fixed):
        require(attempt["trusted"] is True and attempt["canvas_events"] ==
                ["mousemove", "pointerdown", "pointerup", "click"], "canvas input")
    require(diag["samples"] == [[0, 1, 3], [1, 1, 4], [3, 1, 4], [10, 1, 4], [19, 1, 4]],
            "missed click changed revision")
    native, preview = linux["summary"], fixed["summary"]
    require(set(native) == {"solid", "redux", "uikit"}
            and all(type(s["exit"]) is int and s["exit"] == 0 for s in native.values()), "Linux exits")
    require(type(preview["beforeRevision"]) is type(preview["afterRevision"]) is int
            and preview["beforeRevision"] == 1 and preview["afterRevision"] == 2, "scene revision")
    for worker in (preview["worker"], preview["secondWorker"]):
        require(all(type(worker[k]) is int for k in ("instances", "nodes", "revision")), "worker boot")
    require(preview["reloaded"] is True and preview["worker"] == preview["secondWorker"] ==
            dict(engine="JavaScript-C153.9.0", instances=1, nodes=175, revision=1), "worker boot")
    return native, preview


def changes(before, after):
    # Same threshold as tools/e2e/run-linux-debugger.py, applied to the original full captures.
    delta = ImageChops.difference(before, after)
    return sum(delta.convert("L").histogram()[32:])


def theme(before, after, count):
    measured = changes(before, after)
    require(measured > before.width * before.height // 4 and measured == count, "theme repaint")
    require(sum(before.getpixel((200, 500))) < sum(after.getpixel((200, 500))), "theme direction")


def verify_frames(data, frames):
    native, preview = check_runs(data)
    solid = native["solid"]
    for label, entry in (("linux-solid-before", solid), ("linux-solid-after", solid["after"]),
                         ("linux-redux", native["redux"]), ("linux-uikit", native["uikit"]),
                         ("web-before", preview), ("web-after", preview["after"])):
        frame = frames[label]
        require(entry["sha256"] == data["png_sha256"][label] and entry["size"] == list(frame.size)
                and entry["stdev"] == round(max(ImageStat.Stat(frame).stddev), 2) > 8, "capture statistics")
    a, b, c, d = (frames[k] for k in ("linux-solid-before", "linux-solid-after", "web-before", "web-after"))
    theme(a, b, solid["changed"])
    theme(c, d, preview["changed"])
    for native_image, web_image in ((a, c), (b, d)):
        title = native_image.crop((0, 0, 200, 80)).tobytes()
        offsets = [i for i in range(81) if title == web_image.crop((0, i, 200, i + 80)).tobytes()]
        require(offsets == [40], "toolbar offset")
    app = (0, 40, c.width, c.height)
    miss, pending = frames["web-miss"], frames["web-pending"]
    require(ImageChops.difference(c, miss).crop(app).getbbox() is None
            and changes(c, miss) == 31, "miss altered application pixels")
    box = ImageChops.difference(c, pending).crop(app).getbbox()
    require(box == (16, 49, 87, 75) and changes(c, pending) <= c.width * c.height // 4, "focus only")
    require(solid["point"] == [52, 62] and preview["point"] == [52, 102], "recorded targets")
    for point, offset, expected in ((solid["point"], 0, True), (data["runs"]["diagnostic"]["point"], 40, False),
                                    (preview["point"], 40, True)):
        x, y = point
        require((box[0] <= x < box[2] and box[1] <= y - offset < box[3]) is expected, "button position")


def self_test(data, frames):
    """Corrupt in-memory copies only. Each control must fail its intended check."""
    cases = [
        ("archives.linux.sha256", data["archives"]["web"]["sha256"], "archive identity"),
        ("archives.web.members.dist/settings-solid.debug.js.map", "0" * 64, "bundle, manifest or map differs"),
        ("release_inputs.cavetto-dev-host", "0" * 64, "release build inventory"),
        ("archives.web.members.pkg/cavetto_spidermonkey.wasm", "a" * 64, "Web package inventory"),
        ("runs.linux.summary.solid.exit", 1, "Linux exits"),
        ("runs.first.exit", 0, "exit status"),
        ("runs.diagnostic.trusted", False, "canvas input"),
        ("runs.corrected.summary.reloaded", False, "worker boot"),
        ("runs.corrected.summary.worker.instances", True, "worker boot"),
        ("runs.corrected.summary.secondWorker.nodes", 0, "worker boot"),
        ("runs.corrected.summary.beforeRevision", True, "scene revision"),
        ("runs.corrected.summary.afterRevision", 1, "scene revision"),
        ("runs.corrected.summary.point", [52, 62], "recorded targets"),
        ("runs.corrected.summary.changed", 31, "theme repaint"),
    ]
    for path, value, expected in cases:
        trial = deepcopy(data)
        record = trial
        while path not in record:
            key, path = path.split(".", 1)
            record = record[key]
        record[path] = value
        try:
            inventory(trial)
            verify_frames(trial, frames)
        except ValueError as err:
            require(str(err) == expected, "unexpected control failure")
        else:
            raise ValueError("accepted invalid evidence")
    for key in ("web-miss", "web-pending"):
        try:
            theme(frames["web-before"], frames[key], changes(frames["web-before"], frames[key]))
        except ValueError as err:
            require(str(err) == "theme repaint", "unexpected pixel failure")
        else:
            raise ValueError("accepted a toolbar or focus change as an application repaint")
    print(f"Rejected {len(cases) + 2} invalid controls")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archives", nargs=2, type=Path, metavar=("LINUX", "WEB"))
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    sums = (HERE / "SHA256SUMS").read_text().splitlines()
    names = {"README.md", "summary.json", "verify.py", *(key + ".png" for key in PNG)}
    require(sorted(sums) == sorted(f"{digest(HERE / name)}  {name}" for name in names), "local checksums")
    data = json.loads((HERE / "summary.json").read_bytes())
    inventory(data)
    frames = {}
    require(len(set(data["png_sha256"].values())) == len(PNG), "duplicate capture")
    for key in PNG:
        path = HERE / (key + ".png")
        require(digest(path) == data["png_sha256"][key], "PNG checksum")
        with Image.open(path) as img:
            require(img.format == "PNG" and img.size == ((1280, 900) if key.startswith("web") else (960, 680)),
                    "PNG dimensions")
            frames[key] = img.convert("RGB")
    verify_frames(data, frames)
    print("Recorded inputs, click outcomes, eight captures and first failure verified")
    if args.archives:
        for key, path in zip(("linux", "web"), args.archives):
            archive(path, data["archives"][key])
        print("Both archives and all 61 regular files verified")
    else:
        print("Package bytes not supplied")
    if args.self_test:
        self_test(data, frames)


if __name__ == "__main__":
    try:
        main()
    except EvidenceMismatch as exc:
        raise SystemExit(f"Verification failed on {exc}") from None
    except (KeyError, TypeError, ValueError, OSError, tarfile.TarError) as exc:
        raise SystemExit(f"Verification failed ({type(exc).__name__})") from None
