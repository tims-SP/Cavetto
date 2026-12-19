#!/usr/bin/env python3
"""Check the contents of the Core Dev CLI snapshot without launching a Host.

This checks internal consistency. It does not authenticate the archive or
upgrade a recorded target to a new revision or a different device class.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import zipfile

SIGNED = ("combined-web", "signed-native", "signed-web", "signed-web-firefox", "signed-web-webkit")
PREVIEWS = ("foundation", "foundation-narrow", "foundation-web",
            "foundation-web-firefox", "foundation-web-webkit")
STEPS = (
    "article-next article-prev article-page collect skin-switch nav-reader nav-board "
    "save-as save-cancel save-as save-documents nav-board save-as save-documents "
    "nav-board nav-board save-as save-archive nav-board board-remove"
).split()
FRAMES = ("01-reader", "02-board", "03-sidebar", "04-picker", "05-saved",
          "06-updated", "07-rolled-back", "08-recovered")


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def verify_lifecycle(report):
    events = report["lifecycle"]
    confirmed = [e for e in events if e["operation"] == "first_frame"]
    require([r["version"] for r in confirmed] == [1, 1, 2, 1, 2], "incorrect activation sequence")
    require(bool(confirmed[1]["recovery"]), "no failed-trial recovery")
    require({"installation busy", "invalid signature"} <= {e.get("rejected") for e in events},
            "missing busy or integrity failure")
    staged = [e["result"] for e in events if e["operation"] == "stage" and "result" in e]
    require(len(staged) == 4 and len({s["publisher"] for s in staged}) == 1
            and len({s["installation"] for s in staged}) == 1, "installation identity changed")
    packs = [e["result"] for e in events if e["operation"] == "pack"]
    require(len(packs) == 3 and len({p["digest"] for p in packs}) == 3,
            "expected distinct initial, failing and replacement packages")
    require([s["pending"] for s in staged] == [*packs, packs[-1]], "staged digest mismatch")
    rollback = [e["result"] for e in events if e["operation"] == "rollback"]
    require(len(rollback) == 1 and rollback[0]["pending"] == packs[0]
            and rollback[0]["highest"] == packs[-1], "inconsistent rollback")
    removed = [e["result"] for e in events if e["operation"] == "uninstall" and "result" in e]
    require(len(removed) == 1 and removed[0]["packages_removed"] == 3
            and removed[0]["data_policy"] == "retain", "missing uninstall receipt")
    require(staged[-1]["grant_epoch"] == staged[0]["grant_epoch"] + 1
            and report["restore_verified"] and report["grant_epoch_rotated"], "old grant epoch")
    require(report["save_recovery"] == ["recovered", "unknown", "conflict"],
            "missing save recovery or conflict")


def verify_flow(archive, folder, engine, signed, task=False):
    report = json.loads(archive.read(folder + "/report.json"))
    require(report["engine"] == "spidermonkey", f"{folder} engine")
    require(all(report[k] is True for k in ("restarted", "reload", "cancelled", "conflict_preserved")),
            f"{folder} incomplete flow")
    if "web" in folder:
        expected = "firefox" if "firefox" in folder else "webkit" if "webkit" in folder else "chromium"
        require(report["browser"] == expected and report["file_verified"], f"{folder} browser")
        require(len(report["boots"]) == (5 if signed else 2) and
                all(b["engine"] == engine and b["instances"] == 4 for b in report["boots"]),
                f"{folder} Worker proof")
    else:
        require(report["platform"] == "desktop", f"{folder} platform")
    receipt = report["receipt"]
    require(receipt["status"] == "saved" and receipt["bytes"] > 0
            and re.fullmatch(r"[a-f0-9]{64}", receipt["sha256"])
            and receipt["file"] == f'Documents/article-{receipt["sha256"][:16]}.txt',
            f"{folder} receipt")
    require(all(abs(report["indicator_widths"][name] - 34) <= 1
                for name in ("reader", "board", "files", "home", "images", "books", "video")), f"{folder} indicators")
    steps = STEPS.copy()
    if signed:
        steps[11:11] = ["nav-files", "nav-files"]
        steps[17:17] = ["nav-files", "nav-board"]
        verify_lifecycle(report)
    if task:
        steps[11:11] = ["skin-switch", "nav-reader", "nav-board", "save-as", "skin-switch",
                        "save-stop", "nav-board", "save-as", "save-documents"]
    if task or folder == "combined-web":
        steps[:0] = ["nav-board", "nav-reader"]
    require([item[0] for item in report["actions"]] == steps, f"{folder} input sequence")
    for name in (FRAMES if signed else FRAMES[:5]):
        stem = f"{folder}/{name}"
        raw = archive.read(stem + ".png")
        require(raw.startswith(b"\x89PNG\r\n\x1a\n") and len(raw) > 2000, f"{stem} PNG")
        if signed:
            descriptor = json.loads(archive.read(stem + ".json"))["data"]["artifact"]
            require(descriptor["sha256"] == hashlib.sha256(raw).hexdigest()
                    and descriptor["byte_size"] == len(raw), f"{stem} Dev CLI digest")
    return report["feed_sha256"], receipt, len(steps)


def check_indicator_pixels(raw, sample):
    """The 880 x 680 top-tabs capture uses the bundled Skin at scale 1."""
    from io import BytesIO
    from itertools import groupby
    from PIL import Image

    with Image.open(BytesIO(raw)) as image:
        require(image.size == (880, 680), "wrong Shell capture size")
        pixels = image.convert("RGB")
    # Each indicator has a rounded end. Count the longest horizontal span
    # matching the center color in the corresponding tab, excluding its label.
    for name, left, right in (("reader", 20, 82), ("board", 89, 150)):
        maximum = 0
        for y in range(117, 126):
            row = (pixels.getpixel((x, y)) for x in range(left, right))
            for color, group in groupby(row):
                if max(abs(a - b) for a, b in zip(color, (39, 132, 118))) <= 2:
                    maximum = max(maximum, len(list(group)))
        require(abs(maximum - sample["bounds"][name]) <= 1, f"{name} visible indicator width")


def check_navigation_evidence(archive, record, pixels):
    if __package__:
        from .e2e.foundation_motion import check_navigation
    else:
        from e2e.foundation_motion import check_navigation

    for name in ("native", "chromium", "firefox", "webkit", "combined-web"):
        folder = "combined-web/" if name == "combined-web" else "sm-navigation-" + name + "/"
        detail = json.loads(archive.read(folder + "report.json"))
        item = record["combined_web"] if name == "combined-web" else record["navigation"][name]
        matrix = json.loads(archive.read(folder + "matrix.json"))
        require(detail["active_target"] == matrix["activeTarget"]
                and detail["active_target"]["engine"] == detail["engine"] == "spidermonkey"
                and detail["physical_present_ms"] is None, name + " target")
        if name == "combined-web":
            require(item["inputs"] == len(detail["actions"]) and item["receipt"] == detail["receipt"]
                    and item["browser"] == detail["browser"] and item["boots"] == len(detail["boots"])
                    and item["save_recovery"] == detail["save_recovery"], "combined flow")
        else:
            require(detail["actions"] == item["actions"] and [a[0] for a in item["actions"]] ==
                    ["nav-board", "nav-reader"], name + " reversed navigation")
        if name == "native":
            require(detail["platform"] == "desktop" and detail["os"] == "linux", "expected Linux")
        elif name != "combined-web":
            require(detail["browser"] == name and len(detail["boots"]) == 1
                    and detail["boots"][0]["engine"] == record["engine"]
                    and detail["boots"][0]["instances"] == 4, name + " Worker proof")
        motion = json.loads(archive.read(folder + "motion.json"))
        require(detail["motion"] == motion and (name == "combined-web" or motion["samples"] == item["samples"]),
                name + " samples")
        check_navigation(motion)
        for key in ("motion-turn", "motion-reverse"):
            shot = archive.read(folder + key + ".png")
            if pixels:
                check_indicator_pixels(shot, motion["samples"][1 if key == "motion-turn" else 2])
            desc = json.loads(archive.read(folder + key + ".json"))["data"]["artifact"]
            require(desc["sha256"] == detail["captures"][key]["sha256"] == item["captures"][key]["sha256"]
                    == hashlib.sha256(shot).hexdigest() and len(shot) == desc["byte_size"]
                    and detail["captures"][key]["stddev"] >= 1, name + " motion frames")
    return list(record["navigation"])


def check_elf(lib, abi):
    from struct import unpack_from
    require(lib[:6] == b"\x7fELF\x02\x01", f"{abi} expected a little-endian 64-bit ELF")
    expected = {"arm64-v8a":183, "x86_64":62}
    require(unpack_from("<H", lib, 18)[0] == expected[abi], f"{abi} machine mismatch")
    offset = unpack_from("<Q", lib, 32)[0]
    size, count = unpack_from("<HH", lib, 54)
    require(size == 56 and offset + size * count <= len(lib), f"{abi} program headers")
    loaded = False
    for pos in range(offset, offset + size * count, size):
        kind, _, start, address, _, length, _, alignment = unpack_from("<II6Q", lib, pos)
        if kind == 1:
            require(alignment >= 16384 and start % 16384 == address % 16384
                    and start + length <= len(lib), f"{abi} LOAD alignment")
            loaded = True
    require(loaded, f"{abi} missing LOAD segments")


def check_apk_contents(file, abi, metadata):
    with zipfile.ZipFile(file) as apk:
        names = sorted(name for name in apk.namelist() if name.startswith("lib/"))
        require(names == [f"lib/{abi}/libc++_shared.so", f"lib/{abi}/libcavetto_dev_host_android.so"]
                and "classes.dex" in apk.namelist(), f"{abi} APK contents")
        for name in names:
            item = apk.getinfo(name)
            require(item.compress_type == zipfile.ZIP_STORED and item.file_size <= 300 * 1024**2,
                    f"{abi} unexpected library size or compression")
            library = apk.read(item)
            check_elf(library, abi)
        for role, digest in metadata["app_src_sha256"].items():
            start, length = metadata["embedded_source_ranges"][role]
            require(0 <= start < start + length <= len(library)
                    and hashlib.sha256(library[start:start+length]).hexdigest() == digest,
                    f"{abi} embedded source {role}")
        require(all(token in library for token in (b"SpiderMonkey", b"last-save.json", b"freshVmReplay")),
                f"{abi} host revision markers")


def verify_apks(archive, record, downloads):
    packages = json.loads(archive.read("checks/android-archive-checks.json"))
    abis = {"arm64-v8a":"arm64", "x86_64":"x86_64"}
    require(packages == record["android_packages"] and packages.keys() == abis.keys(), "Android package set")
    sources = packages["arm64-v8a"]["app_src_sha256"]
    require(set(sources) == {"shell", "feed-reader", "staging-board", "file-manager"}
            and all(re.fullmatch(r"[a-f0-9]{64}", digest) for digest in sources.values()), "embedded sources")
    for abi, label in abis.items():
        result = packages[abi]
        name = f"Cavetto-{label}-dev.apk"
        require(result["abis"] == [abi] and result["apk"] == name
                and result["app_src_sha256"] == sources and result["page_alignment_kib"] == 16
                and result["v3_signature"] and result["last_save_journal"] and result["new_matrix"]
                and result["android_ui_tested"] is False, f"{abi} archive metadata")
        if downloads:
            check_apk_contents(downloads / name, abi, result)
        if not re.fullmatch(r"[a-f0-9]{64}", record["downloads"][name]):
            raise ValueError(f"{abi} missing digest")
    return list(abis)


def verify_tasks(archive, record, downloads, pixels):
    if __package__:
        from .e2e.foundation_motion import check_navigation
    else:
        from e2e.foundation_motion import check_navigation

    engine = record["engine"]
    targets = ("native", "web-chromium", "web-firefox", "web-webkit")
    receipt = record["receipt"]
    feed = hashlib.sha256(archive.read("inputs/rust-blog.xml")).hexdigest()
    images = 0
    for target in targets:
        folder = "k07-" + target
        report = json.loads(archive.read(folder + "/report.json"))
        require(verify_flow(archive, folder, engine, True, task=True) == (feed, receipt, 35),
                f"{folder} article")
        require(report["physical_present_ms"] is None and report["active_target"]["engine"] == "spidermonkey"
                and report["active_target"] == json.loads(archive.read(folder + "/matrix.json"))["activeTarget"]
                and report["active_target"]["os"] == ("linux" if target == "native" else "web"),
                f"{folder} active engine")
        stages = report["task_watch"]
        require(stages == record["targets"][target]["task_watch"], f"{folder} receipt history")
        first, retry = stages["waiting"], stages["retry"]
        require(first == stages["reattached"] and first["id"] != retry["id"], f"{folder} task identity")
        for start, end, count in ((first, stages["cancelled"], 0), (retry, stages["finished"], receipt["bytes"])):
            require(start["phase"] == "waiting" and end["phase"] == "finished"
                    and start["id"] == end["id"] and 0 < start["revision"] < end["revision"]
                    and start["totalBytes"] == end["totalBytes"] == receipt["bytes"]
                    and start["preparedBytes"] == 0 and end["preparedBytes"] == count, f"{folder} task state")
        check_navigation(report["motion"])
        require(report["motion"] == json.loads(archive.read(folder + "/motion.json")), f"{folder} motion")
        extra = ("motion-turn", "motion-reverse", "task-waiting", "task-cancelled")
        require(set(report["captures"]) == set(FRAMES + extra), f"{folder} frame set")
        for key, item in report["captures"].items():
            stem = folder + "/" + key
            png = archive.read(stem + ".png")
            sidecar = json.loads(archive.read(stem + ".json"))["data"]["artifact"]
            require(hashlib.sha256(png).hexdigest() == item["sha256"] == sidecar["sha256"]
                    and len(png) == sidecar["byte_size"] and item["stddev"] >= 1, stem)
            if pixels and key in extra[:2]:
                check_indicator_pixels(png, report["motion"]["samples"][1 + extra.index(key)])
            images += 1
    startup = json.loads(archive.read("checks/k07-bundle.json"))
    for mode, node in (("desktop", "article-title"), ("motion", "showcase-shell-titlebar")):
        require(startup[mode]["node"] == node and startup[mode]["bounds"]["height"] > 0
                and startup[mode]["activeTarget"]["engine"] == "spidermonkey", f"{mode} launch")
    require(startup["web"]["isolation_headers"] and startup["web"]["activeTarget"]["os"] == "web"
            and startup["web"]["activeTarget"]["engine"] == "spidermonkey", "Web bridge startup")
    for host in ("native", "web"):
        kit = json.loads(archive.read("checks/k07-uikit-" + host + ".json"))
        motion = kit["motion_verified"]
        require(kit["engine"] == "spidermonkey" and kit["host"] == host
                and kit["overlays_verified"] == 10 and motion["motion_spec_report"]["passed"]
                and motion["shared_element_flip"] and motion["virtual_clock_and_trajectory"]
                and motion["transition_and_presence_remount"], f"{host} motion")
        require(len(kit["captures"]) == 5, f"{host} component frame count")
        for shot in kit["captures"].values():
            png = archive.read(shot["path"])
            desc = json.loads(archive.read(shot["path"][:-4] + ".json"))["data"]["artifact"]
            require(len(png) == desc["byte_size"] == shot["bytes"]
                    and hashlib.sha256(png).hexdigest() == desc["sha256"], shot["path"])
    return {"engine":engine, "targets":targets, "uikit_captures":10, "inputs":35 * len(targets), "captures":images,
            "motion_pixels_checked":pixels, "receipt":receipt, "android_ui_tested":False,
            "apk_abis":verify_apks(archive, record, downloads), "download_digests_checked":bool(downloads)}


def verify(archive, downloads=None, pixels=False):
    require(len(set(archive.namelist())) == len(archive.namelist()), "duplicate archive member")
    record = json.loads(archive.read("evidence.json"))
    engine = record["engine"]
    require(engine.startswith("JavaScript-C") and record["architecture_pr"] == 48, "engine or plan")
    require(record["hardware_presentation_ms"] is None, "unexpected physical presentation claim")
    if downloads:
        for name, expected in record["downloads"].items():
            require(Path(name).name == name and name.startswith("Cavetto-"), "invalid filename")
            with (downloads / name).open("rb") as file:
                require(hashlib.file_digest(file, "sha256").hexdigest() == expected, f"{name} checksum")
    if record.get("scope") == "k07-local":
        return verify_tasks(archive, record, downloads, pixels)
    flows = [verify_flow(archive, f, engine, f in SIGNED) for f in (*PREVIEWS, *SIGNED)]
    require(all(flow[:2] == flows[0][:2] for flow in flows), "article contents do not match")
    require(hashlib.sha256(archive.read("inputs/rust-blog.xml")).hexdigest() == flows[0][0],
            "real article input does not match")
    short = json.loads(archive.read("checks/combined-short.json"))
    verify_lifecycle(short)
    short_steps = [item[0] for item in short["actions"]]
    long_steps = [item[0] for item in json.loads(archive.read("combined-web/report.json"))["actions"]]
    require(short["engine"] == "spidermonkey" and short["browser"] == "chromium"
            and short_steps == [step for step in long_steps if step != "article-page"]
            and short["feed_sha256"] == hashlib.sha256(archive.read("inputs/short.xml")).hexdigest()
            and short["receipt"] == record["short_subscription"]["receipt"]
            and short["receipt"]["status"] == "saved" and short["receipt"]["bytes"] == 79
            and short["receipt"]["sha256"] == "b10d88e87da15b188e37f69eccaf31542d33eec538a2725e10e302585a2fa01e",
            "short article")
    for file, host in [("sm-uikit.json", "native"), ("sm-web-uikit.json", "web")]:
        report = json.loads(archive.read(file))
        motion = report["motion_verified"]
        require(report["engine"] == "spidermonkey" and report["host"] == host
                and report["overlays_verified"] == 10 and motion["motion_spec_report"]["passed"]
                and motion["shared_element_flip"] and motion["virtual_clock_and_trajectory"]
                and motion["transition_and_presence_remount"], f"{host} motion")
        for frame in report["captures"].values():
            require(len(archive.read(frame["path"])) == frame["bytes"], f"{host} capture")
    for suffix, os in [("native", "linux"), ("web", "web")]:
        matrix = json.loads(archive.read(f"checks/sm-matrix-{suffix}.json"))
        require(matrix["activeTarget"]["engine"] == "spidermonkey"
                and [row["platform"] for row in matrix["platforms"] if row["active"]] == [os]
                and all(row["l4Eval"] is None for row in matrix["platforms"] if not row["active"]),
                "capability reported for disconnected target")
    debugger = json.loads(archive.read("checks/core-debugger.json"))
    for kind in ("native", "chromium", "firefox", "webkit"):
        for index, run in enumerate(debugger[kind]["runs"]):
            if kind == "native":
                rows = run
            else:
                rows = run["rows"]
                require([s["label"] for s in run["sibling"]] == ["Light Mode", "Dark Mode"],
                        f"{kind} sibling while paused")
            require(rows[0]["reason"] == "breakpoint" and rows[0]["next"] == 7
                    and rows[-1]["engine"] == engine and rows[-1]["returned"] == (14 if index else 24),
                    f"{kind} debugger result")
            if index == 0:
                require(rows[1]["error"] == "stale pause" and rows[2]["next"] == 12
                        and rows[3]["reason"] == "step" and rows[3]["next"] == 24, f"{kind} step")
        require(len(debugger[kind]["runs"]) == 2, f"{kind} disconnect")
    require(record["android"]["runtime"] == "headless" and not record["android"]["gpui_verified"],
            "Android must be reported as headless in this snapshot")
    navigation = check_navigation_evidence(archive, record, pixels)
    abis = verify_apks(archive, record, downloads)
    return {"engine":engine, "flows":len(flows), "signed_flows":len(SIGNED),
            "article_inputs":sum(item[2] for item in flows), "navigation":navigation,
            "short_fixture_inputs":len(short_steps),
            "additional_navigation_inputs":2 * len(navigation), "motion_pixels_checked":pixels,
            "receipt":flows[0][1],
            "android":"headless", "apk_abis":abis, "download_digests_checked":bool(downloads)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--downloads", type=Path, help="Also check the local Linux and Android packages")
    parser.add_argument("--pixels", action="store_true", help="Measure both Shell indicators in the navigation PNGs using Pillow")
    args = parser.parse_args()
    with zipfile.ZipFile(args.evidence) as archive:
        print(json.dumps(verify(archive, args.downloads, args.pixels), ensure_ascii=False, indent=2))
