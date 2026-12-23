"""Run from a trusted checkout. Read candidate blobs as data, never import candidate tools."""
import argparse
import collections
import contextlib
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import tomllib

import architecture_check as arch
from architecture_facts import added, inspect_source, source, TEST, NATIVE

ROOT = Path(__file__).resolve().parents[1]
POLICY = "docs/architecture-policy.json"
CATALOG = "docs/product/catalog.json"
MAP = "docs/ARCHITECTURE_MAP.zh-CN.md"
GOV = (POLICY, MAP, "AGENTS.md", ".github/", "tools/architecture", "tools/docs_catalog.py",
       "tools/rune_web_assets.py", "tools/verify", "tools/matrix_spec.json", "tools/tests/test_docs_catalog.py")
MANIFEST = ("Cargo.toml", "package.json", "Cargo.lock", "package-lock.json")
RULES = json.loads((ROOT / POLICY).read_text())["ratchet"]


def git(*args, data=None):
    return subprocess.run(["git", "--no-replace-objects", "-C", str(ROOT), *args],
                          input=data, stdout=subprocess.PIPE, check=True).stdout


def resolve(ref):
    return git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").decode().strip()


def inventory(ref):
    out = {}
    for row in git("ls-tree", "-rz", ref).split(b"\0"):
        if row:
            info, name = row.split(b"\t", 1)
            mode, kind, oid = info.split()
            if kind != b"blob" or mode not in (b"100644", b"100755"):
                raise ValueError(f"unsupported tree entry {name!r}")
            out[name.decode()] = oid
    return out


def blobs(index, paths):
    names = sorted(set(index).intersection(paths))
    if not names:
        return {}
    response = io.BytesIO(git("cat-file", "--batch", data=b"".join(index[p] + b"\n" for p in names)))
    result = {}
    for p in names:
        oid, kind, size = response.readline().split()
        if kind != b"blob" or oid != index[p]:
            raise ValueError(f"unexpected object for {p}")
        result[p] = response.read(int(size))
        if response.read(1) != b"\n":
            raise ValueError(f"truncated object for {p}")
    return result


def materialize(stack, index, full=False):
    dest = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="cavetto-arch-")))
    paths = [p for p in index if full or p.endswith((*arch.JS_SUFFIXES, *MANIFEST, ".md"))
             or p in (CATALOG, POLICY)]
    for name, content in blobs(index, paths).items():
        file = dest / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(content)
    if full:
        # Allow docs_catalog to verify history against the trusted object database.
        git_dir = git("rev-parse", "--absolute-git-dir").decode().strip()
        (dest / ".git").write_text(f"gitdir: {git_dir}\n")
    return dest


def work_changes(base):
    paths = set()
    for output in (git("diff", "--name-only", "--no-renames", "-z", base, "--"),
                   git("ls-files", "--others", "--exclude-standard", "-z")):
        paths.update(p.decode() for p in output.split(b"\0") if p)
    for name in paths:
        p = ROOT / name
        if p.is_symlink() or not p.resolve().is_relative_to(ROOT):
            raise ValueError(f"unsupported working tree path {name}")
    return paths


def model(root):
    cat = json.loads((root / CATALOG).read_text())
    return arch.validate_architecture_policy(root, cat), cat


def feature_requests(unit, edge):
    """Explicit and default features requested on one dependency edge, including local aliases."""
    pending = list(edge["features"])
    if edge["default_features"]:
        pending.append("default")
    result = set()
    while pending:
        name = pending.pop()
        if name not in result:
            result.add(name)
            pending.extend(unit["features"].get(name, []))
    return result


def graph_facts(graph, rules):
    known = {(x["from"], x["kind"], x["target"]) for x in graph["policy"]["known_violations"]}
    facts = collections.Counter()
    units = {u["name"]: u for u in graph["units"]}
    internal = set(units)
    # Evaluate individual declarations, not the workspace-wide union of activated features.
    for owner, unit in units.items():
        for edge in unit.get("edges", []):
            target = edge["target"]
            restricted = rules.get("restricted_features", {}).get(target)
            if not restricted or target not in units:
                continue
            requested = feature_requests(units[target], edge)
            for feature in set(restricted) & requested:
                facts["DEPENDENCY", owner, edge["cfg"] or "*", edge["dep_kind"], target, feature] += 1
            for name, items in unit["features"].items():
                for item in items:
                    dep, _, feature = item.partition("/")
                    if dep.rstrip("?") == edge["key"] and feature in restricted:
                        facts["DEPENDENCY", owner, edge["cfg"] or "*", name, target, feature] += 1
    for owner, mode, kind, target in graph["scopes"]:
        prefix = "internal_" if target in internal else "external_"
        if (owner, prefix + kind, target) in known:
            facts["EXCEPTION", owner, mode, kind, target] += 1
        if target in rules["business_dependencies"] + rules["engine_dependencies"] + rules["official_ai_dependencies"] or target.startswith("rune-"):
            facts["DEPENDENCY", owner, mode, kind, target] += 1
    for unit in graph["units"]:
        for imp in unit.get("imports", []):
            if (unit["name"], "internal_normal", imp["target"]) in known:
                facts["EXCEPTION", unit["name"], imp["file"], imp["spec"], imp["target"]] += 1
    return facts


def impact(graph, catalog, paths):
    direct = {u["name"] for u in graph["units"] if any(p.startswith(u["dir"] + "/") for p in paths)}
    consumers = direct.copy()
    if any(p in ("Cargo.toml", "Cargo.lock", "package.json", "package-lock.json", POLICY, CATALOG) for p in paths):
        consumers.update(u["name"] for u in graph["units"])
    for p in paths:
        if p.startswith("platforms/web/"):
            consumers.update(("cavetto-rune-web-host", "cavetto-spidermonkey"))
        if p.startswith("platforms/mobile/"):
            consumers.update(("cavetto-dev-host", "cavetto-dev-host-android"))
    while True:
        size = len(consumers)
        consumers.update(u["name"] for u in graph["units"] if consumers.intersection(u["internal_normal_deps"]))
        if len(consumers) == size:
            break
    units = [u for u in graph["units"] if u["name"] in consumers]
    components = {u["component"] for u in units}
    components.update(c["id"] for c in catalog["components"] if any(
        p == f or p.startswith(f.rstrip("/") + "/") for p in paths for f in c["source_paths"]))
    contracts = {c for u in units for c in u.get("contracts", [])}
    features = {f["id"] for f in catalog["features"] if
                components.intersection(f["implemented_by"]) or contracts.intersection(f["contracts"]) or
                any(f.get("spec_path") in u.get("specs", []) for u in units)}
    return dict(direct=sorted(direct), consumers=sorted(consumers), components=sorted(components),
                contracts=sorted(contracts), features=sorted(features),
                tasks=sorted(t["id"] for t in catalog["delivery"]["tasks"] if t["feature"] in features))


def receipts(root, old, new, rules):
    """Check scope and artifact existence for deltas. Never issue a runtime verdict."""
    before = old["delivery"]["decisions"]
    after = new["delivery"]["decisions"]
    for name in before.keys() - after.keys():
        yield "COVERAGE", name, "removed decision"
    for name, choice in after.items():
        if set(choice["targets"]) != set(rules["targets"]):
            yield "COVERAGE", name, "six targets required"
        for target, path in choice["targets"].items():
            prior = before.get(name, {}).get("targets", {}).get(target, {})
            v = path.get("verification")
            if v == prior.get("verification"):
                continue
            if not v:
                yield "COVERAGE", name, f"removed evidence {target}"
                continue
            if v.get("scope") != target and not (target == "Web" and v.get("scope") == "Web Preview"):
                yield "SCOPE", name, target
            evidence = v.get("evidence")
            if not isinstance(evidence, list) or not evidence or not v.get("result"):
                yield "EVIDENCE", name, f"missing artifacts {target}"
                continue
            if v.get("scope") == "Web" and prior.get("verification", {}).get("scope") == "Web Preview" and evidence == prior["verification"]["evidence"]:
                yield "SCOPE", name, "cannot relabel Web Preview as Web"
            for p in evidence:
                if not isinstance(p, str) or not (root / p).resolve().is_relative_to(root) or not (root / p).is_file() or not (root / p).stat().st_size:
                    yield "EVIDENCE", name, f"invalid artifact {p}"
    for group, entries, previous in (("task", new["delivery"]["tasks"], old["delivery"]["tasks"]),
                                     ("feature", new["features"], old["features"])):
        existing = {x["id"]: x for x in previous}
        for item in entries:
            old_item = existing.get(item["id"], {})
            status = item["status"] if group == "task" else item["status"]["verification"]
            was = old_item.get("status") if group == "task" else old_item.get("status", {}).get("verification")
            if status in ("已验证", "verified") and was != status:
                if not item.get("evidence") or item["evidence"] == old_item.get("evidence"):
                    yield "EVIDENCE", item["id"], "verification promoted without new evidence"
                yield "REVIEW-PROMOTION", item["id"], "check exact build, host input, result and per-target receipts"


def dependency_names(path, raw):
    if not raw:
        return set()
    if path.endswith("Cargo.lock"):
        return {p["name"] for p in tomllib.loads(raw.decode())["package"]}
    if path.endswith("package-lock.json"):
        return {p.rsplit("node_modules/", 1)[-1] for p in json.loads(raw).get("packages", {})}
    if path.endswith("package.json"):
        obj = json.loads(raw)
        return {n for k in ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies")
                for n in obj.get(k, {})}
    def collect(obj):
        for k, v in obj.items():
            if isinstance(v, dict):
                if k in ("dependencies", "dev-dependencies", "build-dependencies"):
                    for alias, dep in v.items():
                        yield dep.get("package", alias) if isinstance(dep, dict) else alias
                else:
                    yield from collect(v)
    return set(collect(tomllib.loads(raw.decode())))


# Rules opt in to enforcement by evidence class. Unregistered rules are advisory.
BLOCK = frozenset({"DEPENDENCY", "EXCEPTION", "GOV", "EVIDENCE", "SCOPE", "COVERAGE", "RETIRE",
                   "AI", "ENGINE", "DEV-IMPORT"})
REVIEW = frozenset({
    "REVIEW-PROMOTION", "REVIEW-BOUNDARY", "REVIEW-LICENSE", "REVIEW-DUPLICATE", "REVIEW-API",
    "REVIEW-ASSERT", "REVIEW-PLATFORM", "REVIEW-GOV", "REVIEW-OWNER", "REVIEW-CATALOG",
    "REVIEW-LOCK", "REVIEW-CONTRACT", "REVIEW-UNIT", "REVIEW-HOST", "REVIEW-CFG", "REVIEW-PROVIDER",
    "REVIEW-LOGIC", "REVIEW-DYNAMIC", "REVIEW-IMPORT",
    *("REVIEW-LEGACY-" + group for group in RULES["retirement"]),
})


def outcome(code):
    if code in BLOCK:
        return "errors"
    if code in REVIEW:
        return "review"
    return "info"


def boundary_files(catalog, rules):
    components = {item["id"]: item for item in catalog["components"]}
    result = collections.defaultdict(set)
    for owner, bridges in rules["authority_edges"].items():
        for path in [*components[owner]["source_paths"], *bridges]:
            result[path].add(owner)
    return result


BOUNDARIES = boundary_files(json.loads((ROOT / CATALOG).read_text()), RULES)


def file_checks(path, previous, current, anchor, rules, cache):
    if previous != current and path in BOUNDARIES:
        yield "REVIEW-BOUNDARY", path, "verify authority and lifecycle: " + ", ".join(sorted(BOUNDARIES[path]))
    if path.endswith(MANIFEST):
        new = dependency_names(path, current) - dependency_names(path, previous)
        for name in sorted(new):
            if path.endswith(("Cargo.lock", "package-lock.json")):
                yield "REVIEW-LICENSE", path, name
            elif name in rules["official_ai_dependencies"] + rules["engine_dependencies"] + rules["business_dependencies"]:
                yield "DEPENDENCY", path, name
            else:
                yield "REVIEW-LICENSE", path, name
    if not source(path):
        return
    def parse(data):
        k = (path, hashlib.sha256(data).digest())
        if k not in cache:
            cache[k] = inspect_source(path, data, rules)
        return cache[k]

    now, locations = parse(current)
    old, _ = parse(previous)
    frozen, _ = parse(anchor)
    # Human review signals are deltas against the approved parent, never frozen exceptions.
    for key in now:
        if key[0].startswith("REVIEW-"):
            frozen[key] = old[key]
    for key, count in added(now, old, frozen).items():
        code, _, scope, detail = key
        if outcome(code) == "info" and code.startswith("INFO-"):
            yield code, f"{path}:{locations[key]}", f"{scope} {detail[:160]}"
        elif code == "BINDING":
            if now[key] > 1:
                yield "REVIEW-DUPLICATE", f"{path}:{locations[key]}", f"{scope} {detail} has {now[key]} declarations"
        elif code.startswith("LEGACY-"):
            # Keep inherited observations visible without requesting fresh approval
            # on unrelated changes. Actual additions, revivals and body edits still review.
            if now[key] <= old[key]:
                yield "INFO-" + code, f"{path}:{locations[key]}", "inherited declaration since frozen baseline"
            else:
                yield "REVIEW-" + code, f"{path}:{locations[key]}", "new declaration in a mixed legacy boundary"
        elif code not in ("ASSERT", "API"):
            yield code, f"{path}:{locations[key]}", f"{scope} {detail[:160]} (+{count})"
    if any(k[0] == "API" for k in ((old - now) + (now - old))):
        yield "REVIEW-API", path, "compare public signatures, consumers and behavior"
    if any(k[0] == "ASSERT" for k in (old - now)):
        yield "REVIEW-ASSERT", path, "assertions removed or replaced"
    if path.endswith(NATIVE) and previous != current:
        yield "REVIEW-PLATFORM", path, "inspect permission, lifecycle and host adapters"


def relevant(path):
    return source(path) or path.endswith(MANIFEST) or path in (CATALOG, POLICY)


def verify_host_receipts(directory, candidate, targets):
    """Separate release-side inputs, outside of the commit to avoid self-referential hashes."""
    from verify_core_evidence import verify_backend
    for target in targets:
        base = (directory / target).resolve()
        if not base.is_relative_to(directory.resolve()):
            raise ValueError("unexpected artifact directory")
        receipt = json.loads((base / "receipt.json").read_text())
        if receipt["candidate"] != candidate or receipt["scope"] != target or receipt["result"] != "passed":
            raise ValueError(f"wrong host, commit or result for {target}")
        verify_backend(receipt, target.lower())
        if receipt["input"] != "host" or receipt["engine"] != "spidermonkey" or receipt["scene"] != "cavetto":
            raise ValueError(f"expected Host input and shared path on {target}")
        if type(receipt["frames"]) is not int or receipt["frames"] <= 0:
            raise ValueError(f"no painted frame on {target}")
        for kind in ("trace", "frame"):
            artifact = receipt[kind]
            path = (base / artifact["path"]).resolve()
            if not path.is_relative_to(base) or not path.is_file() or not path.stat().st_size or (
                    hashlib.sha256(path.read_bytes()).hexdigest() != artifact["sha256"]):
                raise ValueError(f"invalid {target} {kind}")


def governance_changes(paths):
    governance = sorted(p for p in paths if p.startswith(GOV))
    product = sorted(p for p in paths if p.startswith(("apps/", "packages/", "crates/", "shared/", "renderers/", "platforms/")) and not TEST.search(p))
    if governance and product and set(governance) != {MAP}:
        yield "GOV", governance[0], f"separate governance changes from {product[0]}"
    for path in governance:
        yield "REVIEW-GOV", path, "independent governance review"


def retirement_changes(areas, debt):
    for area in areas:
        if debt.get("LEGACY-" + area, 0):
            yield "RETIRE", area, f"{debt['LEGACY-' + area]} historical declarations remain"


def validate(args, stack):
    base = resolve(args.base)
    anchor = resolve(RULES["anchor"])
    git("merge-base", "--is-ancestor", anchor, base)
    old_idx, anchor_idx = inventory(base), inventory(anchor)
    if args.candidate:
        head = resolve(args.candidate)
        git("merge-base", "--is-ancestor", base, head)
        current_idx = inventory(head)
        paths = {p for p in current_idx.keys() | old_idx.keys() if old_idx.get(p) != current_idx.get(p)}
        root = materialize(stack, current_idx, full=True)
    else:
        head, root = "worktree", ROOT
        paths = work_changes(base)
    graph, catalog = model(root)
    for hint in args.path:
        if args.action != "plan" or hint.startswith("/") or ".." in Path(hint).parts:
            raise ValueError("--path requires plan and a repository-relative path")
        paths.add(hint)
    report = dict(base=base, candidate=head, anchor=anchor, changed=sorted(paths),
                  impact=impact(graph, catalog, paths), targets=RULES["targets"],
                  units=len(graph["units"]), errors=[], review=[], info=[])
    if args.action == "plan":
        return report
    def record(code, path, detail):
        report[outcome(code)].append([code, path, detail])

    from architecture_rules import validate_policy, protected_inputs
    policy = validate_policy()
    for path in sorted(protected_inputs(policy) & paths):
        if not (root / path).is_file() or not (root / path).stat().st_size:
            record("COVERAGE", path, "registered regression input removed or empty")
        else:
            record("REVIEW-ASSERT", path, "registered evidence changed; verify independent expectations")
    for finding in governance_changes(paths):
        record(*finding)
    if paths.intersection({CATALOG, POLICY}) or any(p.endswith(MANIFEST) for p in paths) or args.all:
        old_graph, old_cat = model(materialize(stack, old_idx))
        frozen_graph = old_graph if anchor == base else model(materialize(stack, anchor_idx))[0]
        for key in added(*(graph_facts(g, RULES) for g in (graph, old_graph, frozen_graph))):
            record(key[0], key[1], " ".join(key[2:]))
        owners = {u["name"]: (u["layer"], u["component"], u["dir"]) for u in old_graph["units"]}
        for u in graph["units"]:
            if u["name"] in owners and owners[u["name"]] != (u["layer"], u["component"], u["dir"]):
                record("REVIEW-OWNER", u["name"], "layer, component or location changed")
        if graph["policy"]["known_violations"] != old_graph["policy"]["known_violations"]:
            for v in graph["policy"]["known_violations"]:
                if v not in old_graph["policy"]["known_violations"]:
                    record("GOV", POLICY, f"new or expanded exception {v['id']}")
        for finding in receipts(root, old_cat, catalog, RULES):
            record(*finding)
        if CATALOG in paths:
            record("REVIEW-CATALOG", CATALOG, "verify behavior, evidence provenance and target coverage")
    for path in sorted(paths):
        if path.endswith(("Cargo.lock", "package-lock.json")):
            record("REVIEW-LOCK", path, "check sources, versions, licenses and redistributability")
        if path not in BOUNDARIES and path.startswith(("tools/node-compat/", "docs/evidence/", "docs/specs/", "schemas/")):
            record("REVIEW-CONTRACT", path, "contract, compatibility or evidence changed")
        if path.endswith((".rs", ".tsx", ".ts", ".js", ".mjs", ".jsx", ".cjs", *NATIVE)) and not source(path) and not path.startswith(("tests/", "benchmarks/", "docs/")):
            record("REVIEW-UNIT", path, "assign production or test ownership")
    selected = set(filter(relevant, paths))
    if args.all:
        selected.update(p for p in anchor_idx.keys() | old_idx.keys() if relevant(p))
        if args.candidate:
            selected.update(p for p in current_idx if relevant(p))
    old, frozen = blobs(old_idx, selected), blobs(anchor_idx, selected)
    report["scanned"] = len(selected)
    cache = {}
    debt = collections.Counter()
    for p in sorted(selected):
        current = (root / p).read_bytes() if (root / p).is_file() else b""
        for finding in file_checks(p, old.get(p, b""), current, frozen.get(p, b""), RULES, cache):
            record(*finding)
        if source(p):
            facts, _ = cache[p, hashlib.sha256(current).digest()]
            for k, count in facts.items():
                if k[0] not in ("ASSERT", "API", "REVIEW-LOGIC"):
                    debt[k[0]] += count
    report["observations"] = dict(debt)
    for finding in retirement_changes(args.retired, debt):
        record(*finding)
    if args.host_receipts:
        verify_host_receipts(args.host_receipts, head, RULES["targets"])
        report["host_receipts"] = "shape and scope checked, provenance review required"
        record("REVIEW-HOST", "receipts", "verify trusted runner, real input and artifacts")
    if args.candidate or args.all or any(p.startswith(("docs/", "schemas/")) or p.endswith(".md") for p in paths):
        import docs_catalog
        with contextlib.redirect_stdout(io.StringIO()):
            if docs_catalog.main(["--repo-root", str(root), "--check"]):
                raise ValueError("catalog failed")
        report["catalog"] = "checked"
    return report


def main():
    start = time.monotonic()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("check", "plan"))
    parser.add_argument("--base", default="HEAD")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--diff", action="store_true", help="worktree, including staged and untracked sources")
    group.add_argument("--candidate", help="exact committed tree, must descend from base")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--affected", action="store_true")
    mode.add_argument("--all", action="store_true")
    parser.add_argument("--path", action="append", default=[], help="planned repository path, repeatable")
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--retired", action="append", default=[], choices=RULES["retirement"])
    parser.add_argument("--host-receipts", type=Path)
    args = parser.parse_args()
    if args.retired:
        args.all = True
    if args.host_receipts and not args.candidate:
        parser.error("host receipts require an exact --candidate")
    if args.action == "plan" and (args.retired or args.host_receipts):
        parser.error("use check for retirement or evidence verification")
    if args.candidate and "--base" not in sys.argv and not any(a.startswith("--base=") for a in sys.argv):
        parser.error("--candidate requires an explicit trusted --base")
    try:
        with contextlib.ExitStack() as stack:
            report = validate(args, stack)
    except (ValueError, TypeError, OSError, KeyError, subprocess.CalledProcessError, SystemExit) as e:
        print(f"INCOMPLETE: {e}", file=sys.stderr)
        return 3
    report["elapsed"] = round(time.monotonic() - start, 3)
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        print(f"{args.action} {report['base']} -> {report['candidate']}  {report['elapsed']}s")
        print(f"{report['units']} units, {len(report['changed'])} paths, {report.get('scanned', 0)} inspected")
        if args.action == "plan":
            print(json.dumps(report["impact"], indent=2))
        for group in ("errors", "review", "info"):
            for row in report[group]:
                print(group, *row)
        if args.action != "plan":
            print("BLOCK" if report["errors"] else "REVIEW" if report["review"] else "PASS")
    return 1 if report["errors"] else 2 if report["review"] else 0
