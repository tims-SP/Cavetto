"""Check the recorded SDK build and failure inventories without running npm."""
import argparse
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
import tarfile


def require(ok, name):
    if not ok:
        raise SystemExit(f"Mismatch in {name}")


def digest(value):
    raw = json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
    return sha256(raw.encode()).hexdigest()


def overlay(original, changes):
    return {k: v for k, v in {**original, **changes}.items() if v is not None}


def check(records):
    first = records["template"]
    working = overlay(first, records["edit"])
    scaffold = {k: v for k, v in first.items() if not k.startswith(("dist/", ".cavetto/"))}
    require(records["scaffold"] == [digest(scaffold)] * 2, "scaffolds")
    require(records["initial"] == [digest(first)] * 2, "independent builds")
    require(records["retry"] == [digest(working)] * 2 and "draft.txt" in working, "retry")
    require(records["source"] == first["src/main.tsx"] != working["src/main.tsx"], "edited template")
    for profile, base, count in (("debug", "dist/app.debug.js", 13), ("release", "dist/app.js", 55)):
        for files, key in ((first, profile), (working, "keep" + profile.title())):
            record = records["builds"][key]
            require(record["source"] == files["src/main.tsx"] and record["config"] == files["cavetto.json"]
                    and record["count"] == count, "module inputs")
            require(record["bundle"] == files[base] and record["manifest"] == files[base + ".manifest.json"]
                    and record["revision"] == "rev-" + files[base][:12], "bundle")
            require(record["map"] == files.get(base + ".map")
                    and (record["map"] is not None) == (profile == "debug"), "source map")
        require(first[base] != working[base], "same-size edit")

    cases = records["negative"]
    require(len(cases) == 8 and [code for _, code in records["commands"]] == [0]*10 + [1]*8 + [0]*4,
            "exit codes")
    for (name, diagnostic, changes, before, after), (step, _) in zip(cases, records["commands"][10:18]):
        require(name == step and diagnostic, "case order")
        files = overlay(working, changes)
        require(digest(files) == before == after, "failure inventory")
        if step == "directory-debug":
            path = "dist/app.debug.js.manifest.json"
            require(path not in files and files[path + "/previous.json"] == working[path], "reserved directory")
        else:
            require(all(files[k] == v for k, v in working.items() if k.startswith("dist/")), "usable outputs")
    fault = records["recovery"]
    require(fault["retried"] == [records["source"]] * 3 and fault["draft"] == sha256(b"my draft").hexdigest()
            and fault["edited"] == sha256(b"my changes").hexdigest(), "interruption")
    require(digest(records) == "ea7663c8aea135ec3d58e76aaa8310a201730a181608c99519100da0ac782379", "sample")


def check_sdk(path, records):
    raw = path.read_bytes()
    require(sha256(raw).hexdigest() == records["archive"], "SDK archive")
    with tarfile.open(path, "r:gz") as source:
        entries = {m.name.removeprefix("package/"): sha256(source.extractfile(m).read()).hexdigest()
                   for m in source if m.isfile()}
        pkg = json.loads(source.extractfile("package/package.json").read())
    require(digest(entries) == records["installed"] and len(entries) == 37
            and entries["dist/notes.tsx"] == records["source"], "installed SDK")
    require(sum(p.endswith(".d.ts") for p in entries) == 21 and pkg["dependencies"] == records["dependencies"]
            and len(pkg["exports"]) == 5 and all(value.removeprefix("./") in entries
            for branch in pkg["exports"].values() for value in branch.values()), "public entry points")


def controls(data):
    for reason, path in [
        ("independent builds", ("initial", 1)), ("retry", ("retry", 0)),
        ("source map", ("builds", "keepDebug", "map")), ("exit codes", ("commands", 10, 1)),
        ("failure inventory", ("negative", 4, 4)), ("interruption", ("recovery", "draft")),
    ]:
        sample = deepcopy(data)
        item = sample
        for part in path[:-1]:
            item = item[part]
        item[path[-1]] = 0
        try:
            check(sample)
        except SystemExit as error:
            require(str(error) == f"Mismatch in {reason}", "negative control")
        else:
            raise SystemExit(f"Accepted {reason}")
    print("Rejected 6 negative controls")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    data = json.loads(Path(__file__).with_name("receipts.json").read_text())
    check(data)
    print("Checked two clean projects, eight failures and recovery")
    if args.sdk:
        check_sdk(args.sdk, data)
        print("Matched 37 SDK files including 21 declarations")
    if args.self_test:
        controls(data)
