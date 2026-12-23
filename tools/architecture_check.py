#!/usr/bin/env python3
"""Layered architecture policy checks for Cavetto.

This module is the single implementation used by ``tools/docs_catalog.py``.
It derives the declared Rust dependency graph directly from every Cargo manifest
(including workspace inheritance, renamed dependencies, target cfg expressions,
optional dependencies and feature gates), checks the real JS/TS import graph,
checks coverage of every source unit, enforces known-violation bookkeeping and
validates Mermaid blocks. It does not execute Cargo.
"""
from __future__ import annotations

import datetime
import fnmatch
import json
import re
import tomllib
from pathlib import Path

if __package__:
    from .rune_web_assets import RUNE_UNUSED_MODULES, RUNE_UNUSED_REVISION, binding_directory, generated_module, snippets
else:
    from rune_web_assets import RUNE_UNUSED_MODULES, RUNE_UNUSED_REVISION, binding_directory, generated_module, snippets

ARCH_POLICY_REL = Path("docs/architecture-policy.json")
ARCH_BEGIN_MARKER = "<!-- BEGIN GENERATED: ARCH_MODEL -->"
ARCH_END_MARKER = "<!-- END GENERATED: ARCH_MODEL -->"

META_KEYS = {"layer", "owner_domain", "component", "role"}
OPTIONAL_META_KEYS = {"specs", "contracts", "concepts"}

# Six delivery targets. "web" maps to the wasm32 WASI/browser targets; the
# native targets model the Rust cfg keys that current manifests use.
TARGET_PROFILES: dict[str, dict[str, object]] = {
    "linux-x86_64": {
        "target_os": "linux", "target_family": "unix", "target_arch": "x86_64",
        "target_env": "gnu", "target_endian": "little", "target_pointer_width": "64",
        "unix": True, "windows": False, "wasm32": False, "debug_assertions": False,
    },
    "windows-x86_64": {
        "target_os": "windows", "target_family": "windows", "target_arch": "x86_64",
        "target_env": "msvc", "target_endian": "little", "target_pointer_width": "64",
        "unix": False, "windows": True, "wasm32": False, "debug_assertions": False,
    },
    "macos-aarch64": {
        "target_os": "macos", "target_family": "unix", "target_arch": "aarch64",
        "target_endian": "little", "target_pointer_width": "64",
        "unix": True, "windows": False, "wasm32": False, "debug_assertions": False,
    },
    "android-aarch64": {
        "target_os": "android", "target_family": "unix", "target_arch": "aarch64",
        "target_env": "", "target_endian": "little", "target_pointer_width": "64",
        "unix": True, "windows": False, "wasm32": False, "debug_assertions": False,
    },
    "ios-aarch64": {
        "target_os": "ios", "target_family": "unix", "target_arch": "aarch64",
        "target_endian": "little", "target_pointer_width": "64",
        "unix": True, "windows": False, "wasm32": False, "debug_assertions": False,
    },
    "web-wasm32": {
        "target_os": "unknown", "target_family": "wasm", "target_arch": "wasm32",
        "target_env": "", "target_endian": "little", "target_pointer_width": "32",
        "unix": False, "windows": False, "wasm32": True, "debug_assertions": False,
    },
}
PROFILE_NAMES = tuple(TARGET_PROFILES)

DEP_KINDS = ("normal", "dev", "build")
VIOLATION_KINDS = {
    "internal_normal", "internal_dev", "internal_build",
    "external_normal", "external_dev", "external_build",
}
VERDICTS = {"violation", "deviation"}
ISSUE_URL_RE = re.compile(r"^https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/issues/\d+$")
LAYER_NAME_RE = re.compile(r"^L\d+-[a-z-]+$|^app$")

JS_SUFFIXES = (".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs")
JS_INDEX_FILES = tuple("index" + s for s in JS_SUFFIXES)
JS_SCAN_PRUNE = {
    "node_modules", ".git", "target", "dist", "build", "coverage",
    ".ibex-source",
}
DEFAULT_JS_ROOTS = ("apps", "packages", "renderers", "shared")
MAX_CLOSURE_PATH = 12


def _require_non_empty_str(obj: dict, key: str, ctx: str) -> str:
    val = obj.get(key)
    if not isinstance(val, str) or not val.strip():
        raise ValueError(f"{ctx}: '{key}' must be a non-empty string")
    return val


def _require_str_list(obj: dict, key: str, ctx: str, *, allow_empty: bool = True) -> list[str]:
    val = obj.get(key)
    if not isinstance(val, list) or not all(isinstance(x, str) and x.strip() for x in val):
        raise ValueError(f"{ctx}: '{key}' must be a list of non-empty strings")
    if not allow_empty and not val:
        raise ValueError(f"{ctx}: '{key}' must not be empty")
    return val


def _check_exact_keys(obj: dict, expected: set[str], ctx: str, *, optional: set[str] | None = None) -> None:
    optional = optional or set()
    keys = set(obj.keys())
    missing = sorted(expected - keys)
    extra = sorted(keys - expected - optional)
    if missing:
        raise ValueError(f"{ctx}: missing required keys {missing}")
    if extra:
        raise ValueError(f"{ctx}: unexpected keys {extra}")


# ---------------------------------------------------------------------------
# Target cfg expression evaluation
# ---------------------------------------------------------------------------

_CFG_TOKEN_RE = re.compile(r'"[^"]*"|[A-Za-z_][A-Za-z0-9_]*|[(),=]')


def eval_cfg_expr(expr: str, profile: dict[str, object], ctx: str) -> bool:
    """Evaluate a Cargo ``cfg(...)`` expression against a target profile."""
    expr = expr.strip()
    if expr.startswith("cfg(") and expr.endswith(")"):
        expr = expr[4:-1]
    tokens = _CFG_TOKEN_RE.findall(expr)
    if not tokens:
        raise ValueError(f"{ctx}: empty cfg expression")
    pos = 0

    def parse() -> bool:
        nonlocal pos
        if pos >= len(tokens):
            raise ValueError(f"{ctx}: truncated cfg expression {expr!r}")
        tok = tokens[pos]
        pos += 1
        if tok in ("all", "any", "not"):
            if pos >= len(tokens) or tokens[pos] != "(":
                raise ValueError(f"{ctx}: expected '(' after {tok} in cfg {expr!r}")
            pos += 1
            values: list[bool] = []
            if pos < len(tokens) and tokens[pos] == ")":
                pos += 1
            else:
                while True:
                    values.append(parse())
                    if pos < len(tokens) and tokens[pos] == ",":
                        pos += 1
                        continue
                    if pos < len(tokens) and tokens[pos] == ")":
                        pos += 1
                        break
                    raise ValueError(f"{ctx}: expected ',' or ')' in cfg {expr!r}")
            if tok == "all":
                return all(values)
            if tok == "any":
                return any(values)
            if len(values) != 1:
                raise ValueError(f"{ctx}: not() takes exactly one argument in cfg {expr!r}")
            return not values[0]
        if pos < len(tokens) and tokens[pos] == "=":
            pos += 1
            if pos >= len(tokens):
                raise ValueError(f"{ctx}: missing value in cfg {expr!r}")
            raw = tokens[pos]
            pos += 1
            expected = raw.strip('"')
            return profile.get(tok) == expected
        value = profile.get(tok)
        return bool(value) if isinstance(value, bool) else value is not None

    result = parse()
    if pos != len(tokens):
        raise ValueError(f"{ctx}: trailing tokens in cfg {expr!r}")
    return result


def _target_matches(cfg: str | None, profile_name: str, ctx: str) -> bool:
    if not cfg:
        return True
    return eval_cfg_expr(cfg, TARGET_PROFILES[profile_name], ctx)


# ---------------------------------------------------------------------------
# Manifest parsing (Rust + npm)
# ---------------------------------------------------------------------------

def _validate_unit_meta(meta: object, ctx: str, layers: dict, domain_ids: set[str],
                        component_map: dict[str, dict], layer_names: list[str], *,
                        repo_root: Path | None = None,
                        known_doc_paths: set[str] | None = None,
                        contract_ids: set[str] | None = None,
                        concept_ids: set[str] | None = None) -> dict[str, object]:
    if not isinstance(meta, dict):
        raise ValueError(f"{ctx}: missing cavetto unit metadata")
    _check_exact_keys(meta, META_KEYS, ctx, optional=OPTIONAL_META_KEYS)
    layer = _require_non_empty_str(meta, "layer", ctx)
    if layer not in layers:
        raise ValueError(f"{ctx}: unknown layer {layer!r}")
    owner_domain = _require_non_empty_str(meta, "owner_domain", ctx)
    if owner_domain not in domain_ids:
        raise ValueError(f"{ctx}: unknown owner_domain {owner_domain!r}")
    component = _require_non_empty_str(meta, "component", ctx)
    if component not in component_map:
        raise ValueError(f"{ctx}: unknown component {component!r}")
    catalog_component = component_map[component]
    if catalog_component.get("owner_domain") != owner_domain:
        raise ValueError(
            f"{ctx}: owner_domain {owner_domain!r} does not match catalog component "
            f"{component} owner_domain {catalog_component.get('owner_domain')!r}"
        )
    role = _require_non_empty_str(meta, "role", ctx)

    specs: list[str] = []
    if "specs" in meta:
        specs = _require_str_list(meta, "specs", ctx, allow_empty=False)
        for sp in specs:
            if not sp.endswith(".md"):
                raise ValueError(f"{ctx}: spec doc {sp!r} must be a markdown path")
            if known_doc_paths is not None and sp not in known_doc_paths:
                raise ValueError(f"{ctx}: spec doc {sp!r} is not registered in catalog.json")
            if repo_root is not None and (repo_root / "docs" / "specs").is_dir() and not (repo_root / sp).is_file():
                raise ValueError(f"{ctx}: missing spec doc {sp!r}")

    unit_contracts: list[str] = []
    if "contracts" in meta:
        unit_contracts = _require_str_list(meta, "contracts", ctx, allow_empty=True)
        for cid in unit_contracts:
            if contract_ids is not None and cid not in contract_ids:
                raise ValueError(f"{ctx}: unknown contract {cid!r}")

    unit_concepts: list[str] = []
    if "concepts" in meta:
        unit_concepts = _require_str_list(meta, "concepts", ctx, allow_empty=True)
        for con_id in unit_concepts:
            if concept_ids and con_id not in concept_ids:
                raise ValueError(f"{ctx}: unknown concept {con_id!r}")

    return {
        "layer": layer,
        "owner_domain": owner_domain,
        "component": component,
        "role": role,
        "specs": specs,
        "contracts": unit_contracts,
        "concepts": unit_concepts,
    }


RUNE_UPSTREAM = "https://github.com/anomalyco/rune"


def reject_retired_engine(value: str, ctx: str) -> None:
    """Catch renamed dependencies, local source paths and retired Git URLs."""
    normalized = value.lower().replace("\\", "/")
    if re.search(
        r"(?:^|[/@:+])(?:cavetto[-_])?gpui|(?:^|/)\.zed-source(?:/|$)|"
        r"zed-industries/zed(?:\.git)?(?:[/?#]|$)", normalized
    ):
        raise ValueError(f"{ctx}: retired UI dependency {value!r}")


def rune_revision(root_data: dict) -> str:
    deps = root_data.get("workspace", {}).get("dependencies", {})
    spec = deps.get("rune")
    if (not isinstance(spec, dict) or spec.get("git") != RUNE_UPSTREAM
            or spec.get("package", "rune") != "rune"
            or {"path", "branch", "tag"}.intersection(spec)
            or not re.fullmatch("[0-9a-f]{40}", str(spec.get("rev", "")))):
        raise ValueError("Cargo.toml: workspace Rune must pin a full upstream Git revision")
    for name, dependency in deps.items():
        package = dependency.get("package", name) if isinstance(dependency, dict) else name
        if not (name.startswith("rune-") or str(package).startswith("rune-")):
            continue
        if (not isinstance(dependency, dict) or dependency.get("git") != RUNE_UPSTREAM
                or dependency.get("rev") != spec["rev"] or package != name
                or {"path", "branch", "tag"}.intersection(dependency)):
            raise ValueError(f"Cargo.toml: {name} must use the same upstream revision as Rune")
    return spec["rev"]


def _parse_dep_table(
    table: object, dep_kind: str, cfg: str | None,
    ws_deps: dict, ctx: str,
) -> list[dict]:
    edges: list[dict] = []
    if not isinstance(table, dict):
        return edges
    for key, raw_spec in table.items():
        if isinstance(raw_spec, str):
            spec: dict = {"version": raw_spec}
        elif isinstance(raw_spec, dict):
            spec = dict(raw_spec)
        else:
            raise ValueError(f"{ctx}: dependency {key!r} has invalid spec")
        if spec.get("workspace") is True:
            inherited = ws_deps.get(key)
            if inherited is None:
                raise ValueError(
                    f"{ctx}: dependency {key!r} uses workspace=true but [workspace.dependencies] has no entry"
                )
            base = dict(inherited) if isinstance(inherited, dict) else {"version": inherited}
            base.update({k: v for k, v in spec.items() if k != "workspace"})
            spec = base
        features = spec.get("features") or []
        if not isinstance(features, list) or not all(isinstance(f, str) and f.strip() for f in features):
            raise ValueError(f"{ctx}: dependency {key!r} features must be a list of strings")
        target_name = spec.get("package", key)
        if not isinstance(target_name, str) or not target_name.strip():
            raise ValueError(f"{ctx}: dependency {key!r} has invalid package name")
        for value in (key, target_name, spec.get("git"), spec.get("path")):
            if isinstance(value, str):
                reject_retired_engine(value, ctx)
        edges.append({
            "key": key,
            "target": target_name,
            "dep_kind": dep_kind,
            "cfg": cfg,
            "optional": bool(spec.get("optional", False)),
            "features": sorted(set(features)),
            "default_features": spec.get("default-features", True) is not False,
        })
    return edges


def _parse_cargo_manifest(repo_root: Path, manifest: Path, ws_root_deps: dict) -> tuple[dict, dict]:
    rel_dir = manifest.parent.relative_to(repo_root).as_posix()
    ctx = f"{rel_dir}/Cargo.toml"
    data = tomllib.loads(manifest.read_text(encoding="utf-8"))
    pkg = data.get("package") or {}
    pkg_name = pkg.get("name")
    if not isinstance(pkg_name, str) or not pkg_name:
        raise ValueError(f"{ctx}: missing [package].name")
    meta = (pkg.get("metadata") or {}).get("cavetto")
    features_raw = data.get("features") or {}
    if not isinstance(features_raw, dict):
        raise ValueError(f"{ctx}: [features] must be a table")
    features: dict[str, list[str]] = {}
    for fname, items in features_raw.items():
        if not isinstance(items, list) or not all(isinstance(i, str) for i in items):
            raise ValueError(f"{ctx}: feature {fname!r} must be a list of strings")
        features[fname] = list(items)

    local_ws = data.get("workspace") if isinstance(data.get("workspace"), dict) else None
    ws_deps = (local_ws or {}).get("dependencies") or ws_root_deps

    edges: list[dict] = []
    for table_key, kind in (("dependencies", "normal"), ("dev-dependencies", "dev"), ("build-dependencies", "build")):
        edges.extend(_parse_dep_table(data.get(table_key), kind, None, ws_deps, ctx))
    target_table = data.get("target")
    if isinstance(target_table, dict):
        for cfg_key, target_cfg in target_table.items():
            if not isinstance(target_cfg, dict):
                continue
            cfg_expr = cfg_key
            if cfg_key.startswith("cfg(") and cfg_key.endswith(")"):
                cfg_expr = cfg_key
            elif not cfg_key.startswith(("cfg(", "target_")):
                raise ValueError(f"{ctx}: unsupported [target.{cfg_key}] table key")
            for table_key, kind in (
                ("dependencies", "normal"), ("dev-dependencies", "dev"), ("build-dependencies", "build")
            ):
                edges.extend(_parse_dep_table(target_cfg.get(table_key), kind, cfg_expr, ws_deps, f"{ctx} [target.{cfg_key}]"))

    # Optional dependencies create an implicit feature of the same name unless
    # the manifest uses `dep:<name>` somewhere.
    dep_tokens = {
        item[4:] for items in features.values() for item in items if item.startswith("dep:")
    }
    optional_keys = {e["key"] for e in edges if e["optional"]}
    implicit_features = {k for k in optional_keys if k not in dep_tokens}

    return {
        "kind": "rust",
        "dir": rel_dir,
        "name": pkg_name,
        "manifest": f"{rel_dir}/Cargo.toml",
        "meta": meta,
        "features": features,
        "optional_keys": optional_keys,
        "implicit_features": implicit_features,
        "edges": edges,
        "has_workspace": local_ws is not None,
        "workspace_members": list((local_ws or {}).get("members") or []),
    }, data


def _iter_repo_cargo_manifests(repo_root: Path) -> set[Path]:
    found: set[Path] = set()
    for dirpath, dirnames, filenames in __import__("os").walk(repo_root):
        dirnames[:] = sorted(
            d for d in dirnames
            if d not in JS_SCAN_PRUNE and d != "vendor"
        )
        if "Cargo.toml" in filenames:
            found.add(Path(dirpath) / "Cargo.toml")
    return found


def _load_js_unit(repo_root: Path, rel_dir: str, layers: dict, domain_ids: set[str],
                  component_map: dict[str, dict], layer_names: list[str], *,
                  known_doc_paths: set[str] | None = None,
                  contract_ids: set[str] | None = None,
                  concept_ids: set[str] | None = None) -> dict:
    manifest = repo_root / rel_dir / "package.json"
    ctx = f"{rel_dir}/package.json"
    if not manifest.is_file():
        raise ValueError(f"{ctx}: missing package.json for declared JS/TS unit")
    data = json.loads(manifest.read_text(encoding="utf-8"))
    pkg_name = _require_non_empty_str(data, "name", ctx)
    meta = data.get("cavetto")
    if not isinstance(meta, dict):
        raise ValueError(f"{ctx}: missing 'cavetto' metadata object")
    meta_fields = _validate_unit_meta(
        meta,
        f"{ctx} cavetto",
        layers,
        domain_ids,
        component_map,
        layer_names,
        repo_root=repo_root,
        known_doc_paths=known_doc_paths,
        contract_ids=contract_ids,
        concept_ids=concept_ids,
    )
    component = meta_fields["component"]
    catalog_component = component_map[component]
    covered = any(
        sp == rel_dir or sp.startswith(rel_dir + "/")
        for sp in catalog_component.get("source_paths", [])
    )
    if not covered:
        raise ValueError(
            f"{ctx}: catalog component {component} source_paths does not cover unit directory {rel_dir!r}"
        )
    return {
        "kind": "npm",
        "dir": rel_dir,
        "name": pkg_name,
        "manifest": f"{rel_dir}/package.json",
        **meta_fields,
        "edges": [],
        "imports": [],
    }


# ---------------------------------------------------------------------------
# JS/TS real import graph
# ---------------------------------------------------------------------------

def _strip_js_comments(text: str) -> str:
    out: list[str] = []
    i = 0
    n = len(text)
    state = "code"
    while i < n:
        c = text[i]
        nxt = text[i + 1] if i + 1 < n else ""
        if state == "code":
            if c == "/" and nxt == "/":
                state = "line_comment"
                out.append("  ")
                i += 2
                continue
            if c == "/" and nxt == "*":
                state = "block_comment"
                out.append("  ")
                i += 2
                continue
            if c in ("'", '"', "`"):
                state = c
            out.append(c)
            i += 1
            continue
        if state == "line_comment":
            if c == "\n":
                state = "code"
                out.append("\n")
            else:
                out.append(" ")
            i += 1
            continue
        if state == "block_comment":
            if c == "*" and nxt == "/":
                state = "code"
                out.append("  ")
                i += 2
                continue
            out.append("\n" if c == "\n" else " ")
            i += 1
            continue
        # inside a string-ish state
        out.append(c)
        if c == "\\" and i + 1 < n:
            out.append(text[i + 1])
            i += 2
            continue
        if (state == "`" and c == "`") or (state in ("'", '"') and c == state):
            state = "code"
        i += 1
    return "".join(out)


_JS_FROM_RE = re.compile(r"""\bfrom\s*["']([^"']+)["']""")
_JS_SIDE_EFFECT_RE = re.compile(r"""\bimport\s*["']([^"']+)["']""")
_JS_DYNAMIC_RE = re.compile(r"""\b(?:require|import)\s*\(\s*["']([^"']+)["']\s*\)""")


def extract_js_imports(text: str, suffix: str = ".js") -> list[tuple[str, int]]:
    """Prefer syntax over spellings. Keep standalone catalog use without extra wheels."""
    try:
        if __package__:
            from .architecture_facts import PARSERS, local_require
        else:
            from architecture_facts import PARSERS, local_require
    except ModuleNotFoundError:
        # The required boundary job imports architecture_facts unconditionally.
        return _legacy_js_imports(text)
    pending = [PARSERS[suffix].parse(text.encode()).root_node]
    imports = []
    while pending:
        node = pending.pop()
        pending.extend(reversed(node.named_children))
        src = None
        if node.type in ("import_statement", "export_statement"):
            src = node.child_by_field_name("source")
        elif node.type == "call_expression":
            callee = node.child_by_field_name("function")
            args = node.child_by_field_name("arguments")
            if (callee and args and args.named_children and
                    (callee.type == "import" or (callee.text == b"require" and not local_require(node)))):
                src = next((a for a in args.named_children if a.type != "comment"), None)
        if src and src.type == "string":
            imports.append((src.text.decode()[1:-1], src.start_point.row + 1))
    return imports


def _legacy_js_imports(text: str) -> list[tuple[str, int]]:
    cleaned = _strip_js_comments(text)
    found: dict[int, str] = {}
    for regex in (_JS_FROM_RE, _JS_SIDE_EFFECT_RE, _JS_DYNAMIC_RE):
        for m in regex.finditer(cleaned):
            found.setdefault(m.start(), m.group(1))
    return [(spec, cleaned.count("\n", 0, start) + 1) for start, spec in sorted(found.items())]


def _resolve_file_candidates(repo_root: Path, base: Path, spec: str, importer_rel: str) -> str:
    resolved_base = base.resolve()
    candidates = [resolved_base]
    candidates += [Path(str(resolved_base) + ext) for ext in (*JS_SUFFIXES, ".json")]
    candidates += [resolved_base / idx for idx in JS_INDEX_FILES]
    repo_resolved = repo_root.resolve()
    for cand in candidates:
        if cand.is_file():
            try:
                return cand.relative_to(repo_resolved).as_posix()
            except ValueError as exc:
                raise ValueError(f"JS import escapes repository root: {spec!r} in {importer_rel}") from exc
    raise ValueError(f"unresolved JS import {spec!r} in {importer_rel}")


def _resolve_js_specifier(repo_root: Path, importer: Path, spec: str) -> tuple[str, str]:
    """Return ("builtin"|"external"|"file", value). For files value is repo-relative."""
    importer_rel = importer.relative_to(repo_root).as_posix()
    if spec.startswith("node:"):
        return "builtin", spec
    if spec.startswith("."):
        return "file", _resolve_file_candidates(repo_root, importer.parent / spec, spec, importer_rel)
    if spec.startswith("/"):
        raise ValueError(f"absolute JS import {spec!r} in {importer_rel}")
    return "external", spec


def _external_package_name(spec: str) -> str:
    if spec.startswith("@"):
        parts = spec.split("/")
        return "/".join(parts[:2])
    return spec.split("/", 1)[0]


def _owning_unit(rel_file: str, units_by_dir: dict[str, dict]) -> dict | None:
    best: dict | None = None
    for d, unit in units_by_dir.items():
        if rel_file == d or rel_file.startswith(d + "/"):
            if best is None or len(d) > len(best["dir"]):
                best = unit
    return best


def _collect_js_imports(repo_root: Path, js_units: list[dict], all_units_by_dir: dict[str, dict],
                        policy: dict, revision: str) -> None:
    js_by_dir = {u["dir"]: u for u in js_units}
    js_by_pkg = {u["name"]: u for u in js_units}
    js_by_dir_sorted = dict(sorted(js_by_dir.items(), key=lambda kv: -len(kv[0])))

    exempt = policy.get("js_scan_exempt")
    if not isinstance(exempt, list) or not all(
        isinstance(e, dict) and isinstance(e.get("prefix"), str) and isinstance(e.get("reason"), str) and e["reason"].strip()
        for e in exempt
    ):
        raise ValueError(f"{ARCH_POLICY_REL.as_posix()}: 'js_scan_exempt' must be a list of {{prefix, reason}} objects")
    public_entries = policy.get("js_public_entries")
    if not isinstance(public_entries, dict):
        raise ValueError(f"{ARCH_POLICY_REL.as_posix()}: 'js_public_entries' must be an object")

    for u in js_units:
        u["imports"] = []
        u["internal_deps"] = set()
        u["external_deps"] = set()

    generated_snippets: dict[Path, set[Path]] = {}
    for dirpath, dirnames, filenames in __import__("os").walk(repo_root):
        dirnames[:] = sorted(d for d in dirnames if d not in JS_SCAN_PRUNE)
        for fname in sorted(filenames):
            if not fname.endswith(JS_SUFFIXES):
                continue
            path = Path(dirpath) / fname
            rel = path.relative_to(repo_root).as_posix()
            owner = _owning_unit(rel, js_by_dir_sorted)
            if owner is None:
                # Both sides of atomic Web publication are generated from
                # different bindings. Never share a snippet graph between them.
                binding = binding_directory(path.relative_to(repo_root))
                check = rel
                if binding is not None:
                    output = repo_root / binding
                    module = path.relative_to(output)
                    check = (Path("pkg") / module).as_posix()
                    if check.startswith("pkg/snippets/"):
                        if output not in generated_snippets:
                            generated_snippets[output] = snippets(output)
                        if generated_module(output, module, generated_snippets[output], revision):
                            continue
                if any(check == e["prefix"] or (e["prefix"].endswith("/") and check.startswith(e["prefix"])) for e in exempt):
                    # Allowed non-unit JS: if the file belongs to another (Rust) unit
                    # directory it is still exempt; it is not treated as a JS unit.
                    continue
                raise ValueError(f"unscanned JS/TS source file: {rel} (declare a JS unit or add js_scan_exempt)")
            text = path.read_text(encoding="utf-8", errors="replace")
            for spec, line in extract_js_imports(text, path.suffix):
                try:
                    kind, value = _resolve_js_specifier(repo_root, path, spec)
                except ValueError as exc:
                    raise ValueError(f"{rel}:{line}: {exc}") from exc
                if kind == "builtin":
                    continue
                if kind == "external":
                    pkg = _external_package_name(value)
                    reject_retired_engine(pkg, f"{rel}:{line}")
                    if pkg in js_by_pkg:
                        target = js_by_pkg[pkg]
                        if value == pkg:
                            if target["name"] != owner["name"]:
                                owner["imports"].append({
                                    "spec": spec, "line": line, "target": target["name"],
                                    "target_file": None, "file": rel,
                                })
                                owner["internal_deps"].add(target["name"])
                            continue
                        subpath = value[len(pkg) + 1:]
                        target_root = (repo_root / target["dir"]).resolve()
                        try:
                            resolved_rel = _resolve_file_candidates(
                                repo_root, target_root / subpath, spec, rel
                            )
                        except ValueError as exc:
                            raise ValueError(f"{rel}:{line}: {exc}") from exc
                        resolved_abs = (repo_root / resolved_rel).resolve()
                        try:
                            resolved_abs.relative_to(target_root)
                        except ValueError as exc:
                            raise ValueError(
                                f"{rel}:{line}: JS package subpath import {spec!r} escapes {target['dir']}"
                            ) from exc
                        kind = "file"
                        value = resolved_rel
                    else:
                        owner["external_deps"].add(pkg)
                        continue
                # kind == "file": find owning JS unit
                target_unit = _owning_unit(value, js_by_dir_sorted)
                if target_unit is None:
                    owning_rust = _owning_unit(value, all_units_by_dir)
                    if owning_rust is not None or any(
                        value == e["prefix"] or (e["prefix"].endswith("/") and value.startswith(e["prefix"]))
                        for e in exempt
                    ):
                        continue
                    raise ValueError(f"{rel}:{line}: JS import {spec!r} resolves to unscanned file {value}")
                if target_unit["name"] == owner["name"]:
                    continue
                target_rel = Path(value).relative_to(Path(target_unit["dir"])).as_posix()
                allowed_entries = public_entries.get(target_unit["name"])
                if not isinstance(allowed_entries, list):
                    raise ValueError(
                        f"{ARCH_POLICY_REL.as_posix()}: js_public_entries missing entry for {target_unit['name']!r}"
                    )
                if target_rel not in allowed_entries:
                    raise ValueError(
                        f"JS public entry bypass: {rel}:{line} imports {target_rel!r} inside {target_unit['dir']} "
                        f"instead of a declared public entry of {target_unit['name']} ({allowed_entries})"
                    )
                owner["imports"].append({
                    "spec": spec, "line": line, "target": target_unit["name"],
                    "target_file": value, "file": rel,
                })
                owner["internal_deps"].add(target_unit["name"])


# ---------------------------------------------------------------------------
# Rust feature + target resolution
# ---------------------------------------------------------------------------

def _active_feature_items(unit: dict, enabled: set[str], edges: list[dict], profile_name: str) -> set[str]:
    """Return optional dependency keys enabled by the feature set."""
    enabled_optional: set[str] = set()
    for feat in enabled:
        items = unit["features"].get(feat, [])
        for item in items:
            if item.startswith("dep:"):
                enabled_optional.add(item[4:])
            elif "/" in item:
                dep_part, rest = item.split("/", 1)
                if dep_part.endswith("?"):
                    dep_key = dep_part[:-1]
                    # only enable feature on an already-enabled optional dep; the
                    # dep itself remains governed by its own gate.
                    continue
                if dep_part in unit["features"]:
                    # dependency feature forwarding through a renamed dependency key
                    pass
                # `dep/feature` enables the optional dep unless cfg excludes it
                if dep_part in unit["optional_keys"]:
                    enabled_optional.add(dep_part)
            elif item in unit["optional_keys"]:
                enabled_optional.add(item)
            elif item in unit["implicit_features"]:
                enabled_optional.add(item)
    if "default" not in enabled and "default" in unit["features"]:
        pass
    return enabled_optional


def _resolve_active_edges(rust_units: dict[str, dict], mode: str) -> dict[str, dict[str, list[dict]]]:
    """Compute active edges for every (profile, unit) under a feature mode.

    ``mode`` is ``default`` (default features, propagated through dependents)
    or ``all`` (every declared feature enabled). Cargo resolves features per
    build, so this is a fixed-point approximation suitable for architecture
    gating, not a replacement for ``cargo metadata``.
    """
    result: dict[str, dict[str, list[dict]]] = {}
    for profile_name in PROFILE_NAMES:
        enabled: dict[str, set[str]] = {}
        for name, unit in rust_units.items():
            if mode == "all":
                feats = set(unit["features"].keys()) | set(unit["implicit_features"])
            else:
                feats = {"default"} if "default" in unit["features"] else set()
            enabled[name] = feats
        active_by_unit: dict[str, list[dict]] = {}

        def compute_active() -> list[tuple[str, dict]]:
            pairs: list[tuple[str, dict]] = []
            for name, unit in rust_units.items():
                opts = _active_feature_items(unit, enabled[name], unit["edges"], profile_name)
                for e in unit["edges"]:
                    if not _target_matches(e["cfg"], profile_name, f"{unit['dir']}/Cargo.toml"):
                        continue
                    if e["optional"] and e["key"] not in opts:
                        continue
                    pairs.append((name, e))
            return pairs

        for _ in range(64):
            changed = False
            pairs = compute_active()
            for from_name, e in pairs:
                target = rust_units.get(e["target"])
                if target is None:
                    continue
                if e["default_features"] and "default" in target["features"] and "default" not in enabled[target["name"]]:
                    enabled[target["name"]].add("default")
                    changed = True
                for feat in e["features"]:
                    if feat not in enabled[target["name"]]:
                        enabled[target["name"]].add(feat)
                        changed = True

            # expand feature items: plain feature names enable other features
            for name, unit in rust_units.items():
                stack = list(enabled[name])
                while stack:
                    feat = stack.pop()
                    for item in unit["features"].get(feat, []):
                        if "/" in item:
                            dep_part, dep_feat = item.split("/", 1)
                            if dep_part.endswith("?"):
                                continue
                            target = None
                            for e in unit["edges"]:
                                if e["key"] == dep_part and e["target"] in rust_units:
                                    target = rust_units[e["target"]]
                                    break
                            if target is not None and dep_feat not in ("", "*"):
                                # dep/feature only applies if the dep edge is active
                                opts_now = _active_feature_items(unit, enabled[name], unit["edges"], profile_name)
                                edge_enabled = any(
                                    e["key"] == dep_part and (not e["optional"] or e["key"] in opts_now)
                                    for e in unit["edges"]
                                )
                                if edge_enabled and dep_feat not in enabled[target["name"]]:
                                    enabled[target["name"]].add(dep_feat)
                                    changed = True
                        elif item.startswith("dep:"):
                            continue
                        elif item in unit["features"] and item not in enabled[name]:
                            enabled[name].add(item)
                            changed = True
            if not changed:
                break
        else:
            raise ValueError(f"feature resolution did not converge for {profile_name}/{mode}")

        pairs = compute_active()
        for name in rust_units:
            active_by_unit[name] = []
        for from_name, e in pairs:
            active_by_unit[from_name].append(e)
        for name, unit in rust_units.items():
            unit.setdefault("_active", {})[f"{profile_name}/{mode}"] = active_by_unit[name]
        result[profile_name] = active_by_unit
    return result


# ---------------------------------------------------------------------------
# Policy validation
# ---------------------------------------------------------------------------

def _validate_known_violations(policy: dict, invariant_ids: set[str], today: datetime.date) -> dict:
    raw = policy.get("known_violations", [])
    if not isinstance(raw, list):
        raise ValueError("architecture policy 'known_violations' must be a list")
    by_key: dict[tuple[str, str, str], dict] = {}
    seen_ids: set[str] = set()
    for idx, ex in enumerate(raw):
        ctx = f"known_violations[{idx}]"
        if not isinstance(ex, dict):
            raise ValueError(f"{ctx} must be an object")
        _check_exact_keys(
            ex,
            {"id", "from", "kind", "target", "invariant", "verdict", "reason", "tracking_issue"},
            ctx,
            optional={"expires_on"},
        )
        ex_id = _require_non_empty_str(ex, "id", ctx)
        if ex_id in seen_ids:
            raise ValueError(f"duplicate known_violations id {ex_id!r}")
        seen_ids.add(ex_id)
        _require_non_empty_str(ex, "from", ctx)
        _require_non_empty_str(ex, "target", ctx)
        _require_non_empty_str(ex, "reason", ctx)
        if ex["kind"] not in VIOLATION_KINDS:
            raise ValueError(f"{ctx} ({ex_id}): invalid kind {ex['kind']!r}")
        if ex["verdict"] not in VERDICTS:
            raise ValueError(f"{ctx} ({ex_id}): invalid verdict {ex['verdict']!r}")
        invariants = [i.strip() for i in ex["invariant"].split(",") if i.strip()]
        if not invariants or any(i not in invariant_ids for i in invariants):
            raise ValueError(f"{ctx} ({ex_id}): invalid invariant refs {ex['invariant']!r}")
        issue = _require_non_empty_str(ex, "tracking_issue", ctx)
        if not ISSUE_URL_RE.match(issue):
            raise ValueError(f"{ctx} ({ex_id}): tracking_issue must be a GitHub issue URL, got {issue!r}")
        if "expires_on" in ex:
            expires = ex["expires_on"]
            if not isinstance(expires, str) or not re.match(r"^\d{4}-\d{2}-\d{2}$", expires):
                raise ValueError(f"{ctx} ({ex_id}): expires_on must be YYYY-MM-DD")
            try:
                expire_date = datetime.date.fromisoformat(expires)
            except ValueError as exc:
                raise ValueError(f"{ctx} ({ex_id}): invalid expires_on {expires!r}") from exc
            if expire_date < today:
                raise ValueError(f"{ctx} ({ex_id}): expired known_violation (expires_on={expires})")
        key = (ex["from"], ex["kind"], ex["target"])
        if key in by_key:
            raise ValueError(f"known_violations[{idx}]: duplicate violation key {key}")
        by_key[key] = ex
    return by_key


def validate_architecture_policy(repo_root: Path, catalog: dict, *, today: datetime.date | None = None) -> dict:
    ctx = ARCH_POLICY_REL.as_posix()
    policy_path = repo_root / ARCH_POLICY_REL
    if not policy_path.is_file():
        raise ValueError(f"missing architecture policy file: {ctx}")
    policy = json.loads(policy_path.read_text(encoding="utf-8"))
    if policy.get("schema") != "cavetto-arch-policy/0.1":
        raise ValueError(f"unsupported architecture policy schema: {policy.get('schema')!r}")

    invariants = policy.get("invariants")
    if not isinstance(invariants, list) or not invariants:
        raise ValueError("architecture policy must define non-empty 'invariants'")
    invariant_ids: set[str] = set()
    for idx, inv in enumerate(invariants):
        ictx = f"invariants[{idx}]"
        if not isinstance(inv, dict):
            raise ValueError(f"{ictx} must be an object")
        _check_exact_keys(inv, {"id", "title", "summary", "source"}, ictx)
        inv_id = _require_non_empty_str(inv, "id", ictx)
        if inv_id in invariant_ids:
            raise ValueError(f"{ictx}: duplicate invariant id {inv_id!r}")
        invariant_ids.add(inv_id)

    layers = policy.get("layers")
    if not isinstance(layers, dict) or not layers:
        raise ValueError("architecture policy must define non-empty 'layers'")
    for layer_name, layer_cfg in layers.items():
        if not LAYER_NAME_RE.match(layer_name):
            raise ValueError(f"invalid layer name {layer_name!r}")
        lctx = f"layers.{layer_name}"
        _check_exact_keys(
            layer_cfg, {"order", "label", "description", "allowed_internal_layers", "forbidden_external_deps"}, lctx
        )
        allowed = _require_str_list(layer_cfg, "allowed_internal_layers", lctx)
        for a in allowed:
            if a not in layers:
                raise ValueError(f"{lctx}: unknown allowed layer {a!r}")
        _require_str_list(layer_cfg, "forbidden_external_deps", lctx)

    domain_ids = {d["id"] for d in catalog["domains"]}
    component_map = {c["id"]: c for c in catalog["components"]}
    contract_ids = {c["id"] for c in catalog["contracts"]}
    concept_ids = {c["id"] for c in catalog.get("concepts", [])}
    known_doc_paths = {d["doc_path"] for d in catalog["domains"]}
    known_doc_paths.update(c["path"] for c in catalog["contracts"])
    known_doc_paths.update(f["spec_path"] for f in catalog["features"] if f.get("spec_path"))
    known_doc_paths.update(
        c["canonical_doc"].split("#", 1)[0].split("::", 1)[0]
        for c in catalog.get("concepts", [])
    )

    rust_units_by_pkg: dict[str, dict] = {}
    rust_units: list[dict] = []
    manifests_seen: set[Path] = set()

    root_cargo = repo_root / "Cargo.toml"
    root_data = tomllib.loads(root_cargo.read_text(encoding="utf-8")) if root_cargo.is_file() else {}
    root_ws_deps = ((root_data.get("workspace") or {}).get("dependencies")) or {}

    revision = rune_revision(root_data)
    _parse_dep_table(root_ws_deps, "normal", None, {}, "Cargo.toml [workspace.dependencies]")
    if "gpui_exception" in policy:
        raise ValueError("retired UI patch exception cannot be restored")
    for pattern in ("tools/upstream/gpui.toml", "tools/prepare_gpui_source.py",
                    "tools/patch_zed_*.py", "platforms/mobile/vendor/gpui-pre-wgpu-*"):
        for old in repo_root.glob(pattern):
            raise ValueError(f"retired UI build path: {old.relative_to(repo_root)}")

    for manifest in sorted(list((repo_root / "crates").glob("*/Cargo.toml")) + list((repo_root / "apps").glob("*/Cargo.toml"))):
        unit, _data = _parse_cargo_manifest(repo_root, manifest, root_ws_deps)
        rel_manifest = unit["manifest"]
        if unit["name"] in rust_units_by_pkg:
            raise ValueError(f"duplicate Rust package name {unit['name']!r}")
        if not isinstance(unit["meta"], dict):
            raise ValueError(f"{rel_manifest}: missing [package.metadata.cavetto]")
        meta_fields = _validate_unit_meta(
            unit["meta"],
            f"{rel_manifest} [package.metadata.cavetto]",
            layers,
            domain_ids,
            component_map,
            list(layers),
            repo_root=repo_root,
            known_doc_paths=known_doc_paths,
            contract_ids=contract_ids,
            concept_ids=concept_ids,
        )
        component = meta_fields["component"]
        catalog_component = component_map[component]
        if rel_manifest not in catalog_component.get("source_paths", []):
            raise ValueError(
                f"{rel_manifest}: catalog component {component} source_paths does not include the manifest"
            )
        unit.update(meta_fields)
        unit.pop("meta", None)
        rust_units_by_pkg[unit["name"]] = unit
        rust_units.append(unit)
        manifests_seen.add(manifest.resolve())

    # Independent workspaces and stray manifests: every Cargo manifest in the
    # repository must be a scanned unit; every [workspace] member must resolve
    # to a scanned unit.
    all_manifests = _iter_repo_cargo_manifests(repo_root)
    unscanned = []
    for manifest in sorted(all_manifests):
        if manifest.resolve() in manifests_seen:
            continue
        probe = tomllib.loads(manifest.read_text(encoding="utf-8"))
        if "package" not in probe and isinstance(probe.get("workspace"), dict):
            continue  # virtual workspace root
        unscanned.append(manifest.relative_to(repo_root).as_posix())
    if unscanned:
        raise ValueError(f"unscanned Cargo manifest(s): {unscanned}")
    unit_dirs = {u["dir"] for u in rust_units}
    for manifest in sorted(all_manifests):
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        ws = data.get("workspace")
        if not isinstance(ws, dict):
            continue
        for member in ws.get("members", []) or []:
            ws_dir = manifest.parent.relative_to(repo_root).as_posix()
            member_dir = Path(ws_dir, member).as_posix() if ws_dir != "." else Path(member).as_posix()
            if member_dir not in unit_dirs:
                raise ValueError(
                    f"{manifest.relative_to(repo_root).as_posix()}: workspace member {member!r} "
                    "is not covered by architecture unit metadata"
                )

    # JavaScript / TypeScript units
    js_dirs = policy.get("js_unit_dirs")
    if not isinstance(js_dirs, list) or not all(isinstance(d, str) and d.strip() for d in js_dirs):
        raise ValueError(f"{ctx}: 'js_unit_dirs' must be a list of directory paths")
    js_units: list[dict] = []
    for rel_dir in js_dirs:
        if not (repo_root / rel_dir).is_dir():
            raise ValueError(f"{ctx}: js_unit_dirs entry {rel_dir!r} does not exist")
        js_units.append(_load_js_unit(
            repo_root,
            rel_dir,
            layers,
            domain_ids,
            component_map,
            list(layers),
            known_doc_paths=known_doc_paths,
            contract_ids=contract_ids,
            concept_ids=concept_ids,
        ))

    units: list[dict] = [*rust_units, *js_units]
    units_by_dir = {u["dir"]: u for u in units}
    names = [u["name"] for u in units]
    if len(set(names)) != len(names):
        dup = sorted({n for n in names if names.count(n) > 1})
        raise ValueError(f"duplicate architecture unit package names: {dup}")
    js_by_pkg = {u["name"]: u for u in js_units}

    # Every package.json with cavetto metadata under JS roots must be declared.
    discovered_js = set()
    for root_name in DEFAULT_JS_ROOTS:
        root = repo_root / root_name
        if not root.is_dir():
            continue
        if root_name in ("apps", "packages"):
            candidates = list(root.glob("*/package.json"))
        else:
            candidates = [root / "package.json"] if (root / "package.json").is_file() else []
            candidates += list(root.glob("*/package.json"))
        for pj in candidates:
            discovered_js.add(pj.parent.relative_to(repo_root).as_posix())
    undeclared_js = sorted(discovered_js - set(js_dirs))
    if undeclared_js:
        raise ValueError(f"JS/TS package.json present but not declared in js_unit_dirs: {undeclared_js}")

    _collect_js_imports(repo_root, js_units, units_by_dir, policy, revision)

    # Resolve Rust edges and feature sets per (profile, mode)
    _resolve_active_edges(rust_units_by_pkg, "default")
    _resolve_active_edges(rust_units_by_pkg, "all")

    exceptions_by_key = _validate_known_violations(policy, invariant_ids, today or datetime.date.today())
    used_exception_keys: set[tuple[str, str, str]] = set()
    unit_exceptions: dict[str, list[dict]] = {}

    def forbidden_match(target: str, patterns: list[str]) -> bool:
        return any(fnmatch.fnmatchcase(target, pat) for pat in patterns)

    # Rust compliance checks across profiles and feature modes
    for unit in rust_units:
        layer_cfg = layers[unit["layer"]]
        allowed_layers = set(layer_cfg["allowed_internal_layers"])
        forbidden = layer_cfg["forbidden_external_deps"]
        for profile_name in PROFILE_NAMES:
            for mode in ("default", "all"):
                active = unit["_active"].get(f"{profile_name}/{mode}", [])
                for e in active:
                    target_name = e["target"]
                    suffix = f"[{profile_name}/{mode}]"
                    if target_name in rust_units_by_pkg:
                        target_layer = rust_units_by_pkg[target_name]["layer"]
                        if target_layer not in allowed_layers:
                            ex_key = (unit["name"], f"internal_{e['dep_kind']}", target_name)
                            if ex_key not in exceptions_by_key:
                                raise ValueError(
                                    f"architecture dependency violation: {unit['name']} ({unit['layer']}) -> "
                                    f"{target_name} ({target_layer}) [{e['dep_kind']} {suffix}] is not allowed by {ctx} "
                                    f"({unit['dir']}/Cargo.toml)"
                                )
                            used_exception_keys.add(ex_key)
                            unit_exceptions.setdefault(unit["name"], []).append(exceptions_by_key[ex_key])
                    elif forbidden_match(target_name, forbidden):
                        ex_key = (unit["name"], f"external_{e['dep_kind']}", target_name)
                        if ex_key not in exceptions_by_key:
                            raise ValueError(
                                f"architecture external dependency violation: {unit['name']} ({unit['layer']}) -> "
                                f"{target_name} [{e['dep_kind']} {suffix}] is forbidden by {ctx} "
                                f"({unit['dir']}/Cargo.toml)"
                            )
                        used_exception_keys.add(ex_key)
                        unit_exceptions.setdefault(unit["name"], []).append(exceptions_by_key[ex_key])

        # table column: union of internal normal deps over all target/mode combos
        deps_union: set[str] = set()
        for profile_name in PROFILE_NAMES:
            for mode in ("default", "all"):
                for e in unit["_active"].get(f"{profile_name}/{mode}", []):
                    if e["dep_kind"] == "normal" and e["target"] in rust_units_by_pkg:
                        deps_union.add(e["target"])
        unit["internal_normal_deps"] = sorted(deps_union)

    # I5 transition freeze: application UI must be TSX, not new Rust/Rune views.
    retiring_ui = policy.get("retiring_ui", [])
    if not isinstance(retiring_ui, list):
        raise ValueError("architecture policy 'retiring_ui' must be a list")
    retiring_by_unit: dict[str, dict] = {}
    for idx, entry in enumerate(retiring_ui):
        rctx = f"retiring_ui[{idx}]"
        if not isinstance(entry, dict):
            raise ValueError(f"{rctx} must be an object")
        _check_exact_keys(entry, {"unit", "component", "reason", "exit_criteria"}, rctx)
        unit_name = _require_non_empty_str(entry, "unit", rctx)
        component_id = _require_non_empty_str(entry, "component", rctx)
        _require_non_empty_str(entry, "reason", rctx)
        _require_non_empty_str(entry, "exit_criteria", rctx)
        if unit_name in retiring_by_unit:
            raise ValueError(f"{rctx}: duplicate retiring_ui unit {unit_name!r}")
        component = component_map.get(component_id)
        if component is None:
            raise ValueError(f"{rctx}: unknown catalog component {component_id!r}")
        if component.get("kind") != "app":
            raise ValueError(f"{rctx}: {component_id!r} must be an app component")
        retiring_by_unit[unit_name] = entry

    rust_by_name = {u["name"]: u for u in rust_units}
    for unit in rust_units:
        component = component_map[unit["component"]]
        if component.get("kind") != "app" or unit["layer"] == "L4-adapter":
            continue
        uses_rune = any(
            target.startswith("rune")
            for mode_key, edges in unit["_active"].items()
            for target in {e["target"] for e in edges}
        )
        if not uses_rune:
            continue
        entry = retiring_by_unit.get(unit["name"])
        if entry is None:
            raise ValueError(
                f"new Rust/Rune application UI is prohibited by I5: {unit['name']} "
                f"({unit['component']}) depends on rune; implement upper-layer UI in SolidJS TSX"
            )
        if entry["component"] != unit["component"]:
            raise ValueError(
                f"retiring_ui component mismatch for {unit['name']}: "
                f"policy {entry['component']!r}, metadata {unit['component']!r}"
            )
    stale_retiring = sorted(set(retiring_by_unit) - set(rust_by_name))
    if stale_retiring:
        raise ValueError(
            f"stale retiring_ui entries (unit removed, delete freeze record): {stale_retiring}"
        )

    # JS compliance checks
    for unit in js_units:
        layer_cfg = layers[unit["layer"]]
        allowed_layers = set(layer_cfg["allowed_internal_layers"])
        forbidden = layer_cfg["forbidden_external_deps"]
        for imp in unit["imports"]:
            target_unit = js_by_pkg[imp["target"]]
            target_layer = target_unit["layer"]
            if target_layer not in allowed_layers:
                is_prod_to_dev = target_layer == "L5-devtools" and unit["layer"] in {
                    "app", "L6-prod-composition", "L6-bench-composition"
                }
                ex_key = (unit["name"], "internal_normal", target_unit["name"])
                if ex_key not in exceptions_by_key:
                    detail = " (production unit imports L5 dev-only tool)" if is_prod_to_dev else ""
                    raise ValueError(
                        f"architecture dependency violation (JS): {unit['name']} ({unit['layer']}) -> "
                        f"{target_unit['name']} ({target_layer}) [{imp['file']}:{imp['line']} imports {imp['spec']!r}] "
                        f"is not allowed by {ctx}{detail}"
                    )
                used_exception_keys.add(ex_key)
                unit_exceptions.setdefault(unit["name"], []).append(exceptions_by_key[ex_key])
        for pkg in sorted(unit["external_deps"]):
            if forbidden_match(pkg, forbidden):
                ex_key = (unit["name"], "external_normal", pkg)
                if ex_key not in exceptions_by_key:
                    raise ValueError(
                        f"architecture external dependency violation (JS): {unit['name']} ({unit['layer']}) -> "
                        f"{pkg} is forbidden by {ctx}"
                    )
                used_exception_keys.add(ex_key)
                unit_exceptions.setdefault(unit["name"], []).append(exceptions_by_key[ex_key])
        unit["internal_normal_deps"] = sorted(unit["internal_deps"])

    # Unit-level cycle detection across internal normal edges (Rust + JS)
    graph: dict[str, set[str]] = {u["name"]: set() for u in units}
    for unit in rust_units:
        for e in unit["edges"]:
            if e["dep_kind"] == "normal" and e["target"] in rust_units_by_pkg:
                graph[unit["name"]].add(e["target"])
    for unit in js_units:
        graph[unit["name"]].update(unit["internal_deps"])
    state: dict[str, int] = {}

    def _visit(node: str, trail: list[str]) -> None:
        cur = state.get(node, 0)
        if cur == 1:
            cycle = " -> ".join(trail[trail.index(node):] + [node])
            raise ValueError(f"architecture dependency cycle detected: {cycle}")
        if cur == 2:
            return
        state[node] = 1
        for dep in sorted(graph.get(node, set())):
            _visit(dep, trail + [node])
        state[node] = 2

    for name in graph:
        _visit(name, [])

    # G02: production / benchmark assembly closure must not reach L5 devtools.
    for profile_name in PROFILE_NAMES:
        for root_unit in rust_units:
            if root_unit["layer"] not in ("L6-prod-composition", "L6-bench-composition"):
                continue
            # BFS over active normal edges only (dev/build deps never enter a
            # production artifact).
            queue: list[tuple[str, list[str]]] = [(root_unit["name"], [root_unit["name"]])]
            seen = {root_unit["name"]}
            while queue:
                current, path = queue.pop(0)
                cur_unit = rust_units_by_pkg[current]
                active = cur_unit.get("_active", {}).get(f"{profile_name}/default", [])
                for e in active:
                    if e["dep_kind"] != "normal":
                        continue
                    target = e["target"]
                    if target not in rust_units_by_pkg:
                        continue
                    new_path = path + [target]
                    if len(new_path) > MAX_CLOSURE_PATH:
                        raise ValueError(f"dependency closure path too deep from {root_unit['name']}: {new_path}")
                    if rust_units_by_pkg[target]["layer"] == "L5-devtools":
                        raise ValueError(
                            f"production assembly closure violation: {root_unit['name']} "
                            f"({root_unit['layer']}) reaches L5 devtools {target} via "
                            f"{' -> '.join(new_path)} [{profile_name}]"
                        )
                    if target not in seen:
                        seen.add(target)
                        queue.append((target, new_path))

    # Preserve the deployment scope of individual edges for debt comparisons.
    scopes = {
        (u["name"], profile, edge["dep_kind"], edge["target"])
        for u in rust_units for profile, edges in u["_active"].items() for edge in edges
    }
    for unit in rust_units:
        unit["_active"] = {}  # drop bulky working state from returned model

    stale_keys = sorted(set(exceptions_by_key.keys()) - used_exception_keys)
    if stale_keys:
        raise ValueError(f"stale known_violations in {ctx}: {stale_keys}")

    return {
        "policy": policy,
        "rune_revision": revision,
        "units": units,
        "unit_exceptions": unit_exceptions,
        "scopes": sorted(scopes),
    }


# ---------------------------------------------------------------------------
# Rendering + Mermaid checks
# ---------------------------------------------------------------------------

def render_architecture_model_block(arch: dict, catalog: dict | None = None) -> str:
    policy = arch["policy"]
    layers = policy["layers"]

    def display_layer(unit: dict) -> str:
        layer = unit["layer"]
        return layer.partition("-")[0] if layer.startswith(("L5-", "L6-")) else layer

    units = sorted(
        arch["units"],
        key=lambda u: (layers[u["layer"]]["order"], u["dir"]),
    )
    unit_exceptions = arch["unit_exceptions"]
    lines: list[str] = [ARCH_BEGIN_MARKER, ""]

    if catalog is not None:
        lines.extend([
            "### 3.1 逻辑领域、Component 与物理单元映射（自动生成）",
            "",
            "逻辑领域（Domain）与 Component 取自 [catalog.json](product/catalog.json)；物理单元取自各 `Cargo.toml` / `package.json` 的 cavetto 元数据。同一 Component 可对应多个物理单元。",
            "",
            "| 逻辑领域 | Component | 物理单元（层级） |",
            "|---|---|---|",
        ])
        units_by_component: dict[str, list[dict]] = {}
        for u in units:
            units_by_component.setdefault(u["component"], []).append(u)
        for dom in catalog["domains"]:
            dom_comps = [c for c in catalog["components"] if c.get("owner_domain") == dom["id"]]
            for comp in dom_comps:
                mapped = units_by_component.get(comp["id"], [])
                if mapped:
                    cell = "、".join(f"`{u['name']}` ({display_layer(u)})" for u in mapped)
                else:
                    cell = "—（文档/契约型 Component）"
                lines.append(f"| `{dom['id']}` {dom['name']} | `{comp['id']}` {comp['name']} | {cell} |")
        lines.append("")

    lines.extend([
        f"### {'3.2' if catalog is not None else '3.1'} 分层单元清单（自动生成，请勿手改）",
        "",
        "| 层级 | 类型 | 单元路径 | 包名 | 归属域 | Component | 规范文档 | 内部依赖（normal） | 合规状态 |",
        "|---|---|---|---|---|---|---|---|---|",
    ])
    for u in units:
        deps_str = ", ".join(f"`{d}`" for d in u.get("internal_normal_deps", [])) or "—"
        specs = u.get("specs") or []
        specs_str = "、".join(f"[`{Path(s).name}`](../{s})" for s in specs) or "—"
        exs = unit_exceptions.get(u["name"], [])
        if exs:
            ids = []
            for e in exs:
                if e["id"] not in ids:
                    ids.append(e["id"])
            status_str = "待清理: " + ", ".join(
                f"`{eid}`({next(e['verdict'] for e in exs if e['id'] == eid)})" for eid in ids
            )
        else:
            status_str = "合规"
        kind_label = "Rust" if u["kind"] == "rust" else "JS/TS"
        lines.append(
            f"| `{display_layer(u)}` | {kind_label} | [`{u['dir']}`](../{u['dir']}) | `{u['name']}` | "
            f"`{u['owner_domain']}` | `{u['component']}` | {specs_str} | {deps_str} | {status_str} |"
        )

    sec = "3.3" if catalog is not None else "3.2"
    lines.extend([
        "",
        f"### {sec} 已登记的待清理违规（自动生成）",
        "",
        "| ID | 来源 | 依赖类型 | 目标 | 违反不变式 | 裁决 | 清理 Issue | 到期 | 原因 |",
        "|---|---|---|---|---|---|---|---|---|",
    ])
    for ex in policy.get("known_violations", []):
        issue = ex.get("tracking_issue", "")
        issue_cell = f"[#{issue.rstrip('/').split('/')[-1]}]({issue})" if issue else "—"
        lines.append(
            f"| `{ex['id']}` | `{ex['from']}` | `{ex['kind']}` | `{ex['target']}` | `{ex['invariant']}` | "
            f"`{ex['verdict']}` | {issue_cell} | {ex.get('expires_on', '—')} | {ex['reason']} |"
        )

    sec = "3.4" if catalog is not None else "3.3"
    lines.extend([
        "",
        f"### {sec} UI 引擎来源（I2 / A13，自动生成）",
        "",
        f"- 通过 [工作区依赖](../Cargo.toml) 绑定 [Rune 上游提交](https://github.com/anomalyco/rune/commit/{arch['rune_revision']})。",
        "- 在干净检出上运行 `python3 tools/verify_rune_dependencies.py`，核验锁定后的完整依赖图和渲染器接线。",
        "",
        ARCH_END_MARKER,
    ])
    return "\n".join(lines)


def replace_generated_arch_block(map_text: str, rendered_block: str) -> str:
    start = map_text.find(ARCH_BEGIN_MARKER)
    end = map_text.find(ARCH_END_MARKER)
    if start == -1 or end == -1 or end < start:
        raise ValueError(
            f"docs/ARCHITECTURE_MAP.zh-CN.md must contain {ARCH_BEGIN_MARKER} ... {ARCH_END_MARKER}"
        )
    end += len(ARCH_END_MARKER)
    return map_text[:start] + rendered_block + map_text[end:]


_MERMAID_HTML_TAG_RE = re.compile(r"<[A-Za-z!/][^>\n]*>")
_MERMAID_HTMLLABELS_TRUE_RE = re.compile(r'htmlLabels"?\s*:\s*true', re.IGNORECASE)


def check_mermaid_blocks(repo_root: Path, markdown_files: list[Path]) -> int:
    """Reject HTML tags / HTML labels inside Mermaid fences; return block count."""
    count = 0
    for md_file in markdown_files:
        if not md_file.is_file():
            continue
        rel = md_file.relative_to(repo_root).as_posix() if md_file.is_relative_to(repo_root) else str(md_file)
        lines = md_file.read_text(encoding="utf-8").splitlines()
        in_block = False
        for line_no, line in enumerate(lines, start=1):
            stripped = line.strip().lower()
            if not in_block and stripped == "```mermaid":
                in_block = True
                count += 1
                continue
            if in_block and line.strip() == "```":
                in_block = False
                continue
            if not in_block:
                continue
            m = _MERMAID_HTML_TAG_RE.search(line)
            if m:
                raise ValueError(
                    f"{rel}:{line_no}: Mermaid block contains HTML tag {m.group(0)!r}; "
                    "use native Mermaid labels / Markdown Strings instead (A3)"
                )
            if _MERMAID_HTMLLABELS_TRUE_RE.search(line):
                raise ValueError(f"{rel}:{line_no}: Mermaid block enables htmlLabels: true (A3)")
    return count


if __name__ == "__main__":
    import sys
    if sys.argv[1:2] == ["audit"]:
        from architecture_rules import main as audit
        raise SystemExit(audit(sys.argv[2:]))
    try:
        from architecture_gate import main
    except ImportError as exc:
        print(f"INCOMPLETE: {exc}. Install tools/architecture-requirements.txt", file=sys.stderr)
        raise SystemExit(3)
    raise SystemExit(main())
