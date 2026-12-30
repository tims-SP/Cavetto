"""Check recorded review outcomes and file identity. This does not assess glyphs."""
import argparse
import hashlib
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
PAIRS = [("zhb/first", "zhb/new1"), ("zhb/high", "zhb/newhigh"),
         ("mix/first", "mix/newmix"), ("zhb/limited", "zhb/newlimited")]
RUNS = {item for pair in PAIRS for item in pair} | {"latin/control"}


def require(ok, subject):
    if not ok:
        raise ValueError(subject)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_run(case, row, data, original):
    limited = case.endswith("limited")
    high = case.endswith("high")
    chinese = case.startswith("zhb/")
    fixed = chinese and not high and not limited
    expected = "not-verified" if limited else "fixed-title-check" if fixed else "manual-glyph-review"
    build = "before" if case in {a for a, _ in PAIRS} else "after"
    scale = 2 if high else 1
    require(row["build"] == build and row["result"] == expected, case)
    require(row["scale"] == scale and row["verifyHeight"] == 38 * scale, case)
    require(row["exit"] == 0 and row["uninstalled"] == ["before", "review", "after"], case)
    require(row["fingerprint"] == dict(review=True, narrow=True, restored=True), case)
    require(row["limitedFontconfig"] is limited, case)
    for code in ("U+7B14", "U+8BB0"):
        require(row["fontconfigFamilies"][code] == (0 if limited else 15), case)
    title = row["title"]
    require(title["spanMs"] >= 4000 and title["maxGapMs"] >= title["firstGapMs"] > 0, case)
    require(title["invalid"] is limited and title["firstEqualsLast"] and not title["changesMs"], case)
    widths = ([7, 7] if limited else [18, 19]) if chinese else None
    require(title["firstWidths"] == title["lastWidths"] == widths, case)
    images = row["images"]
    names = {"first.png", "last.png", "preselected.png", "review.png", "narrow.png", "restored.png"}
    if limited:
        names.add("invalid.png")
        require(row["failure"] == "AssertionError" and row["stage"] == "review evidence", case)
        require(images["invalid.png"] == images["first.png"], case)
    require(set(images) == names and images["first.png"] == images["last.png"], case)
    require(images["review.png"] == images["restored.png"], case)
    if original:
        folder = original / case
        report = folder / "report.json"
        require(digest(report) == row["reportSha256"], case)
        raw = json.loads(report.read_bytes())
        require(raw["desktopSha256"] == data["builds"][build]["elf"], case)
        require(raw["cliSha256"] == data["cli"]["sha256"], case)
        fixture = data["fixtures"][case.split("/")[0]]
        require(all(raw[k] == v for k, v in fixture.items()), case)
        require(raw["verifyButton"]["physicalHeight"] == row["verifyHeight"], case)
        for key in row.keys() - {"reportSha256", "build", "verifyHeight"}:
            require(raw[key] == row[key], f"{case} {key}")
        for name in names:
            require(digest(folder / name) == images[name], f"{case} {name}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--original", type=Path, help="Root containing zhb, mix and latin")
    parser.add_argument("--desktop-run", type=Path, help="Root containing tests, notices and x11wy46")
    args = parser.parse_args()
    data = json.loads((HERE / "summary.json").read_bytes())
    runs = data["runs"]
    require(set(runs) == RUNS and sum(r["title"]["samples"] for r in runs.values()) == 1983, "runs")
    for case, row in runs.items():
        check_run(case, row, data, args.original)
    for before, after in PAIRS:
        require(runs[before]["images"]["first.png"] == runs[after]["images"]["first.png"], before)
    files = data["published"]
    require(set(files) == {p.name for p in HERE.glob("*.png")} and len(files) == 9, "PNG set")
    for name, (case, image) in files.items():
        require(digest(HERE / name) == runs[case]["images"][image], name)
        if args.original:
            require((HERE / name).read_bytes() == (args.original / case / image).read_bytes(), name)

    tests, smoke = data["managerTests"], data["desktopSmoke"]
    require(tests["release"] == smoke["release"] == data["builds"]["after"]["release"], "revision")
    regular, notices = tests["regular"], tests["isolatedDunst"]
    require(not regular["failed"] and not notices["failed"] and not notices["ignored"], "failures")
    require(len(regular["passed"]) == 17 and len(notices["passed"]) == 2, "groups")
    require("font_guidance_depends_on_the_verified_app_name" in regular["passed"], "guidance")
    require(regular["ignored"] == notices["passed"], "notification coverage")
    require(len(set(regular["passed"] + notices["passed"])) == 19, "unique tests")
    require(smoke["status"] == "passed" and smoke["elfSha256"] == data["builds"]["after"]["elf"], "ELF")
    require(smoke["x11"]["frames"] == 11 and smoke["wayland"]["frames"] == 13, "smoke frames")
    require(smoke["wayland"]["exits"] == dict(save=0, disconnect=1, reopen=0, mixed=0, inherited=0),
            "display loss and recovery")
    if args.desktop_run:
        for directory, group in (("tests", regular), ("notices", notices)):
            require(digest(args.desktop_run / directory / "log") == group["logSha256"], directory)
        for kind, name in (("x11", "report.json"), ("wayland", "wayland/summary.json")):
            path = args.desktop_run / "x11wy46" / "results" / name
            require(digest(path) == smoke[kind]["reportSha256"], kind)
            for frame in json.loads(path.read_bytes())["frames"]:
                image = frame["image"]
                require(Path(image).name == image and image.endswith(".png"), kind)
                require(digest(path.parent / image) == frame["sha256"], kind)
    print("Records consistent. Two missing-glyph failures retained. No acceptance decision.")


if __name__ == "__main__":
    main()
