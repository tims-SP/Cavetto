"""Offline check of the recorded Test SDK samples. Runs no Host, npm or application code."""
from argparse import ArgumentParser
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
import tarfile

HERE = Path(__file__).resolve().parent


def same(actual, expected):
    if json.dumps(actual, sort_keys=True) != json.dumps(expected, sort_keys=True):
        raise ValueError("inconsistent SDK sample")


def digest(p):
    with p.open("rb") as f:
        h = sha256()
        for part in iter(lambda: f.read(1024 * 1024), b""):
            h.update(part)
    return h.hexdigest()


def validate(record):
    before, after = record["packages"]
    for package in before, after:
        same(sorted(package["files"]), ["README.md", "index.d.mts", "index.d.ts", "index.mjs",
                                        "package.json", "src/index.ts"])
    same(before["archive"], "9402c415a86207be2a1b61302e697ccc0a34559cfc518c1a8eb44d8682b43073")
    same(after["archive"], "ce0a149fef553822143efd1cd091a96563b142bc2b4175a17a094ef9e7ee07a1")
    failed, installed, direct, smoke = record["linux"]
    same([r["case"] for r in record["linux"]], ["first-install", "green-install", "green-direct", "smoke1"])
    same([r["exit"] for r in record["linux"]], [1, 0, 0, 0])
    same(failed["module"], before["files"]["index.mjs"])
    same(failed["driverRun"], installed["driverRun"])
    same(direct["driverRun"], record["driver"])
    same(failed["reason"], "restart/navigation failed on run 0")
    for run in [installed, direct, smoke]:
        same(run["module"], after["files"]["index.mjs"])
    for run in installed, direct:
        same(run["result"], {"ok": True, "replays": 20, "eventsRecorded": 40})
    same(smoke["result"]["ok"], True)
    f = smoke["result"]["facts"]
    same([f["capabilityCount"], f["nodes"], f["reported"]["test_run_step"]], [16, 175, True])
    same([f["sameSessionAndGeneration"], f["routed"]], [True, "theme-toggle-btn"])
    same([f["LayoutComplete"], f["FrameComplete"]], ["complete", "complete"])
    same(f["before"], {"title": "Light Mode", "revision": 1, "frame": 2})
    same(f["after"], {"title": "Dark Mode", "revision": 2, "frame": 5})
    same([f["missingRoot"], f["missingRoute"], f["missingRestart"]],
         ["NODE_NOT_FOUND", "UNSUPPORTED_CAPABILITY", "UNSUPPORTED_CAPABILITY"])
    same(f["passed"], {"run": "passed", "attempts": 1, "steps": 3})
    same(f["controlled"], {"run": "failed", "attempts": 1, "steps": 1})


def reject_mutations(record):
    for path, changed in [
        (("linux", 0, "exit"), 0), (("linux", 1, "result", "replays"), 19),
        (("linux", 2, "result", "eventsRecorded"), 39),
        (("linux", 1, "module"), record["linux"][0]["module"]),
        (("after", "frame"), 2), (("FrameComplete",), "pending"),
        (("missingRoot",), "UNSUPPORTED_CAPABILITY"), (("controlled", "run"), "passed"),
    ]:
        copy = deepcopy(record)
        item = copy if path[0] == "linux" else copy["linux"][3]["result"]["facts"]
        for key in path[:-1]:
            item = item[key]
        item[path[-1]] = changed
        try:
            validate(copy)
        except ValueError:
            continue
        raise ValueError("accepted mutated SDK sample")


def verify_archive(path, expected):
    same(digest(path), expected["archive"])
    with tarfile.open(path, "r:gz") as archive:
        files = archive.getmembers()
        same(sorted(m.name for m in files), sorted("package/" + f for f in expected["files"]))
        for m in files:
            same(m.isfile(), True)
            same(sha256(archive.extractfile(m).read()).hexdigest(), expected["files"][m.name[8:]])


if __name__ == "__main__":
    parser = ArgumentParser()
    for key in ("previous", "package", "repo", "host", "bundle"):
        parser.add_argument("--" + key, type=Path)
    args = parser.parse_args()
    record = json.loads((HERE / "summary.json").read_text())
    validate(record)
    reject_mutations(record)
    for path, expected in zip([args.previous, args.package], record["packages"]):
        if path:
            verify_archive(path, expected)
    if args.repo:
        pkg = args.repo / "packages/cavetto-test-sdk"
        for name, value in record["packages"][1]["files"].items():
            same(digest(pkg / name), value)
        driver = (args.repo / "tools/e2e/run-sdk-and-replay.mjs").read_bytes()
        same(sha256(driver).hexdigest(), record["driver"])
        installed = driver.replace(b"../../packages/cavetto-test-sdk/index.mjs", b"@cavetto/test-sdk")
        same(sha256(installed).hexdigest(), record["linux"][1]["driverRun"])
        fixtures = args.repo / "tools/e2e/fixtures/installed-test-sdk"
        same(digest(fixtures / "scenario.mts"), "59154c0a248f1b444946b0ae54a94829bcfe470c9d4fac4f8903c86e2381e1b5")
        smoke = installed.split(b"const dataDir = fs.mkdtempSync")[0] + (fixtures / "smoke-tail.mjs").read_bytes()
        same(sha256(smoke).hexdigest(), record["linux"][3]["driverRun"])
    if args.host:
        same(digest(args.host), record["inputs"]["cavetto-dev-host"])
    if args.bundle:
        for suffix in ["", ".map", ".manifest.json"]:
            path = args.bundle.with_name(args.bundle.name + suffix)
            same(digest(path), record["inputs"]["settings-solid.debug.js" + suffix])
    print("Linux SDK samples OK. Mutations rejected 8. Checked extra inputs",
          sorted(k for k, v in vars(args).items() if v))
