"""Compare the reviewed API plan with a runtime-gaps.mts report.

Spec: docs/specs/node-compat.md
Only update name presence. Scope and behavioral acceptance remain human-reviewed.
"""
import argparse
import csv
import json
from collections import Counter
from pathlib import Path


def compare(report, rows):
    counts = report["counts"]
    modules = {item["name"] for item in report["rows"]}
    if (report["reference"] != "24.24.0" or counts["modules"] != len(modules)
            or counts["registered"] != len(modules) or counts["unreadable"]):
        raise ValueError("Need a complete, readable Node 24.24.0 inventory")
    missing = set()
    for module in report["rows"]:
        if not module["registered"] or module["unreadable"]:
            raise ValueError(f"Incomplete module: {module['name']}")
        for field, kind in (("missing", "顶层"), ("missingPrototypeMembers", "原型")):
            missing.update((module["name"], kind, key) for key in module[field])
    if len(missing) != counts["missing"] + counts["missingPrototypeMembers"]:
        raise ValueError("Inconsistent inventory counts")
    seen = set()
    changes = []
    for row in rows:
        batch, module, kind, name, category, status, check = row
        key = module, kind, name
        if (key in seen or module not in modules or kind not in ("顶层", "原型")
                or not all((batch, name, category, check))):
            raise ValueError(f"Invalid or duplicate worklist entry: {key}")
        seen.add(key)
        if status == "按范围排除":
            continue
        expected = "尚缺名称" if key in missing else "已补齐名称"
        if status != expected:
            changes.append(f"{batch} {module}.{name} {status} -> {expected}")
            row[5] = expected
    # A new export may expose previously unscanned prototype members.
    return changes, sorted(missing - seen)


def remaining(report, rows):
    """Expand missing parents for planning without changing the reviewed baseline."""
    children = {}
    for module in report["rows"]:
        for entry in module["blockedPrototypeMembers"]:
            key, member = entry["key"], entry["member"]
            if key not in module["missing"] or not member:
                raise ValueError(f"Invalid prototype dependency: {module['name']}.{key}")
            group = children.setdefault((module["name"], key), [])
            if member in group:
                raise ValueError(f"Duplicate prototype dependency: {module['name']}.{key}.{member}")
            group.append(member)
    if sum(map(len, children.values())) != report["counts"]["blockedPrototypeMembers"]:
        raise ValueError("Inconsistent blocked prototype counts")
    result = []
    for row in rows:
        batch, module, kind, name, _, status, check = row
        if status != "尚缺名称":
            continue
        result.append(row)
        if kind == "顶层":
            for member in children.get((module, name), []):
                result.append([batch, module, "原型", f"{name}.{member}", "依赖顶层导出",
                               "等待顶层", f"补齐 {name} 后核验原型。{check}"])
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("--update", action="store_true", help="refresh reviewed name statuses in the CSV")
    parser.add_argument("--remaining", type=Path, help="export remaining in-scope names including blocked prototypes")
    args = parser.parse_args()
    source = Path(__file__).with_name("api-worklist.csv")
    if args.remaining and args.remaining.resolve() in (source.resolve(), args.report.resolve()):
        parser.error("--remaining must use a separate output path")
    with source.open(encoding="utf-8-sig", newline="") as handle:
        header, *rows = csv.reader(handle)
    report = json.loads(args.report.read_text(encoding="utf-8"))
    changes, unknown = compare(report, rows)
    for line in changes:
        print(line)
    for module, kind, name in unknown:
        print(f"Unclassified {kind} {module}.{name}")
    for batch in sorted({r[0] for r in rows}):
        print(batch, dict(Counter(r[5] for r in rows if r[0] == batch)))
    if unknown or report["counts"]["typeDifferences"]:
        raise SystemExit("Review new names or export type differences before updating the plan")
    if args.remaining and "blockedPrototypeMembers" not in report["counts"]:
        parser.error("Regenerate the inventory with runtime-gaps.mts to include blocked prototypes")
    expanded = remaining(report, rows) if "blockedPrototypeMembers" in report["counts"] else None
    if expanded is not None:
        print("In scope", dict(Counter((r[2], r[5]) for r in expanded)))
    if changes:
        if not args.update:
            raise SystemExit("Name status changed. Review the diff or run with --update")
        with source.open("w", encoding="utf-8", newline="") as handle:
            csv.writer(handle, lineterminator="\n").writerows([header, *rows])
    if args.remaining and expanded is not None:
        header[3] = "名称"
        with args.remaining.open("w", encoding="utf-8-sig", newline="") as handle:
            csv.writer(handle, lineterminator="\n").writerows([header, *expanded])


if __name__ == "__main__":
    main()
