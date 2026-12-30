import sys, json, zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent / "work"))
from tools.verify_remount import check_remount, verify_remount_pair

folder = Path(sys.argv[1])
both = {}
for target in ["linux", "web"]:
    host = folder / target
    with zipfile.ZipFile(folder / (target + ".zip"), "w", zipfile.ZIP_DEFLATED) as z:
        for path in (host / "remount").rglob("*"):
            if path.is_file():
                z.write(path, path.relative_to(host))
    with zipfile.ZipFile(folder / (target + ".zip")) as z:
        both[target] = {"remount": check_remount(z, target)}
        print(
            target,
            [row["client_tree_rss_kib"] for row in json.loads(z.read("remount/report.json"))["cycles"]],
        )
verify_remount_pair(both)
print(json.dumps(both))
