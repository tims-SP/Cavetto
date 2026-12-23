#!/usr/bin/env python3
"""Validate docs/product/catalog.json and generate read-only docs/product/feature-catalog.md."""
from __future__ import annotations

import argparse
import ast
from graphlib import CycleError, TopologicalSorter
import hashlib
import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import architecture_check  # noqa: E402

ARCH_POLICY_REL = Path("docs/architecture-policy.json")
ARCH_MAP_REL = Path("docs/ARCHITECTURE_MAP.zh-CN.md")
ARCH_BEGIN_MARKER = "<!-- BEGIN GENERATED: ARCH_MODEL -->"
ARCH_END_MARKER = "<!-- END GENERATED: ARCH_MODEL -->"

DOM_ID_RE = re.compile(r"^DOM-[A-Z]{3}$")
CMP_ID_RE = re.compile(r"^CMP-[A-Z0-9-]+$")
CTR_ID_RE = re.compile(r"^CTR-[A-Z0-9.-]+$")
FTR_ID_RE = re.compile(r"^FTR-[A-Z]{3}-\d{3}$")
CON_ID_RE = re.compile(r"^CON-[A-Z0-9-]+$")
HIST_ID_RE = re.compile(r"^(PR#\d+|COMMIT#[0-9a-f]{7,40})$")
COMMIT_HEX_RE = re.compile(r"^[0-9a-f]{7,40}$")
# These are historical index edges only. They neither resolve current source
# citations nor convert older evidence files to a new schema.
_HISTORY_SUCCESSORS = {
    "concepts": {
        "CON-ANDROID-GPUI": "CON-ANDROID-RUNE",
        "CON-GPUI-HOST-RENDERER": "CON-RUNE-HOST-RENDERER",
        "CON-GPUI-COMPOSITOR": "CON-RUNE-COMPOSITOR",
        "CON-GPUI-UPSTREAM-PIN": "CON-RUNE-UPSTREAM-PIN",
    },
    "contracts": {
        "CTR-GPUI-UPSTREAM-PLAN": "CTR-RUNE-UPSTREAM-PLAN",
        "CTR-MATRIX-SPEC-V1": "CTR-MATRIX-SPEC-V2",
        "CTR-BROWSER-BENCH-V1": "CTR-BROWSER-BENCH-V2",
        "CTR-EVIDENCE-RECORD-0.1": "CTR-EVIDENCE-RECORD-0.2",
        "CTR-EVIDENCE-SPAN-0.1": "CTR-EVIDENCE-SPAN-0.2",
        "CTR-EVIDENCE-EVENT-0.1": "CTR-EVIDENCE-EVENT-0.2",
        "CTR-EVIDENCE-LOG-0.1": "CTR-EVIDENCE-LOG-0.2",
        "CTR-EVIDENCE-OBS-0.1": "CTR-EVIDENCE-OBS-0.2",
    },
}
HIST_URL_RE = re.compile(r"^https://github\.com/[^/]+/[^/]+/(pull/\d+|commit/[0-9a-f]{7,40})$")
HIST_KINDS = {"pr", "commit"}
SLUG_RE = re.compile(r"^[a-z0-9-]+$")
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+$")

CMP_KINDS = {"crate", "runtime", "adapter", "app", "platform", "tooling", "planned"}
CMP_STATUSES = {"existing", "planned"}
CTR_KINDS = {"schema", "spec", "protocol"}
CTR_STATUSES = {"active", "draft", "accepted"}
COMPLEXITIES = {"simple", "complex"}
DECISION_STATUSES = {"proposed", "accepted", "rejected", "deprecated"}
DEVELOPMENT_STATUSES = {"not_started", "in_progress", "implemented", "blocked"}
VERIFICATION_STATUSES = {"not_verified", "partial", "verified", "regressed"}
RELATION_KEYS = ("depends_on", "enables", "conflicts_with", "supersedes", "related_to")

MD_LINK_RE = re.compile(r"\[[^\]]*\]\(([^)]+)\)")
CODE_SYMBOL_SUFFIXES = (".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".py", ".json")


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


def _optional_str_list(obj: dict, key: str, ctx: str) -> list[str]:
    if key not in obj:
        return []
    return _require_str_list(obj, key, ctx, allow_empty=True)


def _check_exact_keys(obj: dict, expected: set[str], ctx: str) -> None:
    missing = sorted(expected - set(obj.keys()))
    extra = sorted(set(obj.keys()) - expected)
    if missing:
        raise ValueError(f"{ctx}: missing required keys {missing}")
    if extra:
        raise ValueError(f"{ctx}: unexpected keys {extra}")


def _check_allowed_keys(obj: dict, required: set[str], optional: set[str], ctx: str) -> None:
    missing = sorted(required - set(obj.keys()))
    extra = sorted(set(obj.keys()) - (required | optional))
    if missing:
        raise ValueError(f"{ctx}: missing required keys {missing}")
    if extra:
        raise ValueError(f"{ctx}: unexpected keys {extra}")


def _strip_anchor(path_str: str) -> str:
    return path_str.split("#", 1)[0].split("::", 1)[0]


def _split_ref(ref: str) -> tuple[str, str | None, str | None]:
    if "::" in ref:
        path_part, sym = ref.split("::", 1)
        return path_part, "::", sym
    if "#" in ref:
        path_part, frag = ref.split("#", 1)
        return path_part, "#", frag
    return ref, None, None


def _extract_brace_blocks(text: str, header_re: re.Pattern[str]) -> list[str]:
    blocks: list[str] = []
    n = len(text)
    for m in header_re.finditer(text):
        idx = text.find("{", m.end() - 1)
        if idx == -1:
            continue
        depth = 0
        i = idx
        in_str = False
        escaped = False
        in_line_comment = False
        while i < n:
            ch = text[i]
            if in_line_comment:
                if ch == "\n":
                    in_line_comment = False
                i += 1
                continue
            if in_str:
                if escaped:
                    escaped = False
                elif ch == "\\":
                    escaped = True
                elif ch == '"':
                    in_str = False
                i += 1
                continue
            if ch == "/" and i + 1 < n and text[i + 1] == "/":
                in_line_comment = True
                i += 2
                continue
            if ch == '"':
                in_str = True
                i += 1
                continue
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    blocks.append(text[idx + 1 : i])
                    break
            i += 1
    return blocks


def _rust_symbol_exists(text: str, symbol_expr: str) -> bool:
    parts = [p for p in symbol_expr.split("::") if p]
    if not parts:
        return False
    leaf = parts[-1]
    item_pat = re.compile(
        rf"(?:^|\s)(?:pub(?:\([^)]*\))?\s+)?(?:default\s+|async\s+|unsafe\s+|const\s+|extern\s+\"[^\"]+\"\s+)*"
        rf"(?:struct|enum|trait|fn|type|const|static|mod|macro_rules!)\s+{re.escape(leaf)}\b",
        re.MULTILINE,
    )
    impl_pat = re.compile(rf"\bimpl\b[^{{]*\b{re.escape(leaf)}\b", re.MULTILINE)
    if len(parts) == 1:
        return bool(item_pat.search(text) or impl_pat.search(text))

    parent = parts[-2]
    # 1. Methods / associated items inside `impl ... Parent` or `trait Parent`
    impl_trait_pat = re.compile(
        rf"(?:^|\s)(?:unsafe\s+)?(?:trait\s+{re.escape(parent)}\b|impl(?:<[^>]+>)?\s+(?:[A-Za-z0-9_:<>]+\s+for\s+)?{re.escape(parent)}\b)[^{{;]*\{{",
        re.MULTILINE,
    )
    for body in _extract_brace_blocks(text, impl_trait_pat):
        if re.search(rf"(?:^|\s)(?:pub(?:\([^)]*\))?\s+)?(?:default\s+|async\s+|unsafe\s+|const\s+)?(?:fn|type|const)\s+{re.escape(leaf)}\b", body, re.MULTILINE):
            return True

    # 2. Enum variants inside `enum Parent { ... }`
    enum_pat = re.compile(rf"(?:^|\s)(?:pub(?:\([^)]*\))?\s+)?enum\s+{re.escape(parent)}\b[^{{;]*\{{", re.MULTILINE)
    for body in _extract_brace_blocks(text, enum_pat):
        # Match top-level variant identifiers (outside nested braces)
        depth = 0
        top_chars: list[str] = []
        for ch in body:
            if ch in "{([":
                depth += 1
            elif ch in "})]":
                depth = max(0, depth - 1)
            elif depth == 0:
                top_chars.append(ch)
        top_text = "".join(top_chars)
        if re.search(rf"(?:^|,|\s){re.escape(leaf)}\b", top_text, re.MULTILINE):
            return True

    # 3. Struct fields inside `struct Parent { ... }`
    struct_pat = re.compile(rf"(?:^|\s)(?:pub(?:\([^)]*\))?\s+)?struct\s+{re.escape(parent)}\b[^{{;]*\{{", re.MULTILINE)
    for body in _extract_brace_blocks(text, struct_pat):
        if re.search(rf"^\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?{re.escape(leaf)}\s*:", body, re.MULTILINE):
            return True

    # 4. Module-qualified fallback (mod Parent { ... } or file-level item)
    if (item_pat.search(text) or impl_pat.search(text)) and re.search(rf"\b{re.escape(parent)}\b", text):
        return True
    return False


def _js_ts_symbol_exists(text: str, symbol_expr: str) -> bool:
    parts = [p for p in symbol_expr.replace(".", "::").split("::") if p]
    if not parts:
        return False
    sym = parts[-1]
    decl_pat = re.compile(
        rf"(?:^|\s)(?:export\s+(?:default\s+)?)?(?:declare\s+)?(?:async\s+)?"
        rf"(?:function\*?|class|interface|type|enum|const|let|var|namespace)\s+{re.escape(sym)}\b",
        re.MULTILINE,
    )
    export_list_pat = re.compile(rf"export\s*\{{[^}}]*\b{re.escape(sym)}\b[^}}]*\}}", re.DOTALL)
    cjs_pat = re.compile(rf"(?:module\.exports\b[^{{;]*\b{re.escape(sym)}\b|exports\.{re.escape(sym)}\b)")
    method_pat = re.compile(rf"^\s*(?:public\s+|private\s+|protected\s+|readonly\s+|async\s+)*{re.escape(sym)}\s*\(", re.MULTILINE)
    if decl_pat.search(text) or export_list_pat.search(text) or cjs_pat.search(text):
        return True
    if len(parts) >= 2 and method_pat.search(text) and re.search(rf"\b{re.escape(parts[-2])}\b", text):
        return True
    return False


def _python_symbol_exists(text: str, symbol_expr: str) -> bool:
    parts = [p for p in symbol_expr.replace(".", "::").split("::") if p]
    if not parts:
        return False
    tree = ast.parse(text)
    if len(parts) == 1:
        target = parts[0]
        for node in tree.body:
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) and node.name == target:
                return True
            if isinstance(node, ast.Assign):
                for t in node.targets:
                    if isinstance(t, ast.Name) and t.id == target:
                        return True
        return False
    cls_name, attr_name = parts[-2], parts[-1]
    for node in ast.walk(tree):
        if isinstance(node, ast.ClassDef) and node.name == cls_name:
            for item in node.body:
                if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef)) and item.name == attr_name:
                    return True
    return False


def _json_pointer_exists(text: str, pointer: str) -> bool:
    if not pointer.startswith("/"):
        return False
    data = json.loads(text)
    cur = data
    for raw_seg in pointer.lstrip("/").split("/"):
        seg = raw_seg.replace("~1", "/").replace("~0", "~")
        if isinstance(cur, dict) and seg in cur:
            cur = cur[seg]
        elif isinstance(cur, list) and seg.isdigit() and int(seg) < len(cur):
            cur = cur[int(seg)]
        else:
            return False
    return True


# The catalog and its generated Markdown repeat the same references. Cache
# successful symbol checks only for this invocation, keyed by source content.
_VerifiedSymbols = set[tuple[str, str, bytes]]


def verify_code_ref(
    repo_root: Path, ref: str, *, context: str, verified: _VerifiedSymbols | None = None,
) -> None:
    path_part, sep, symbol = _split_ref(ref)
    if not path_part:
        raise ValueError(f"{context}: empty path in reference {ref!r}")
    target = (repo_root / path_part).resolve()
    try:
        target.relative_to(repo_root.resolve())
    except ValueError as exc:
        raise ValueError(f"{context}: reference escapes repo root: {ref!r}") from exc
    if not target.exists():
        raise ValueError(f"{context}: missing target '{ref}'")
    if sep is None or symbol is None:
        return
    if not symbol.strip():
        raise ValueError(f"{context}: empty symbol anchor in '{ref}'")
    if not target.is_file():
        raise ValueError(f"{context}: symbol anchor requires a file target: '{ref}'")
    text = target.read_text(encoding="utf-8")
    suffix = target.suffix.lower()
    key = (suffix, symbol, hashlib.sha256(text.encode("utf-8")).digest())
    if verified is not None and key in verified:
        return
    if suffix == ".rs":
        if not _rust_symbol_exists(text, symbol):
            raise ValueError(f"{context}: missing Rust symbol '{symbol}' in '{path_part}'")
    elif suffix in (".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"):
        if not _js_ts_symbol_exists(text, symbol):
            raise ValueError(f"{context}: missing JS/TS symbol '{symbol}' in '{path_part}'")
    elif suffix == ".py":
        if not _python_symbol_exists(text, symbol):
            raise ValueError(f"{context}: missing Python symbol '{symbol}' in '{path_part}'")
    elif suffix == ".json":
        if not _json_pointer_exists(text, symbol):
            raise ValueError(f"{context}: missing JSON pointer '{symbol}' in '{path_part}'")
    if verified is not None:
        verified.add(key)



DELIVERY_STATES = {
    "待分析", "待开发", "开发中", "待集成", "待验证", "部分完成",
    "验收失败", "已验证", "已阻塞", "已废弃", "已被替代",
}
DELIVERY_TARGETS = ("Windows", "macOS", "Linux", "Android", "iOS", "Web")
PRODUCT_GATES = {
    "M7-RELEASE": ("Linux",),
    **{f"M8-{target.upper()}": (target,) for target in DELIVERY_TARGETS if target != "Linux"},
    "M8-PORTS": DELIVERY_TARGETS,
    "M9-FINAL": DELIVERY_TARGETS,
}


def _delivery_decisions(delivery: dict, repo_root: Path | None) -> dict:
    choices = delivery["decisions"]
    if not isinstance(choices, dict) or not choices:
        raise ValueError("delivery.decisions must be a non-empty object")
    for name, choice in choices.items():
        if not re.fullmatch(r"[a-z][a-z0-9-]*", name) or not isinstance(choice, dict):
            raise ValueError(f"invalid delivery decision {name!r}")
        _check_exact_keys(choice, {"title", "contract", "targets"}, name)
        for field in ("title", "contract"):
            _require_non_empty_str(choice, field, name)
        if not isinstance(choice["targets"], dict) or set(choice["targets"]) != set(DELIVERY_TARGETS):
            raise ValueError(f"{name}: expected one route per product platform")
        for target, route in choice["targets"].items():
            ctx = f"{name}/{target}"
            if not isinstance(route, dict):
                raise ValueError(f"{ctx}: expected a platform route")
            _check_allowed_keys(route, {"path", "adapter", "remaining"}, {"verification"}, ctx)
            for field in ("path", "adapter"):
                _require_non_empty_str(route, field, ctx)
            if "verification" not in route:
                _require_non_empty_str(route, "remaining", ctx)
                continue
            proof = route["verification"]
            if not isinstance(proof, dict):
                raise ValueError(f"{ctx}: invalid verification")
            _check_exact_keys(proof, {"scope", "level", "result", "evidence"}, ctx)
            preview = proof["scope"] == "Web Preview" and target == "Web"
            if proof["scope"] != target and not preview:
                raise ValueError(f"{ctx}: evidence belongs to a different platform")
            if proof["level"] == "production":
                if preview or route["remaining"] != "":
                    raise ValueError(f"{ctx}: preview or outstanding checks cannot pass production")
            elif proof["level"] == "runtime":
                _require_non_empty_str(route, "remaining", ctx)
            else:
                raise ValueError(f"{ctx}: invalid verification level")
            _require_non_empty_str(proof, "result", ctx)
            refs = _require_str_list(proof, "evidence", ctx, allow_empty=False)
            if len(refs) != len(set(refs)):
                raise ValueError(f"{ctx}: duplicate verification evidence")
            for ref in refs:
                path = Path(ref)
                if (path.parts[:2] != ("docs", "evidence") or ".." in path.parts
                        or path.as_posix() != ref or "\\" in ref or "#" in ref
                        or (repo_root is not None and (
                            not (repo_root / path).is_file()
                            or (repo_root / path).resolve() != repo_root.resolve() / path))):
                    raise ValueError(f"{ctx}: missing verification evidence {ref!r}")
    return choices


def delivery_queue(catalog: dict, repo_root: Path | None = None) -> dict:
    """Validate release work separately from the catalog's feature decisions."""
    delivery = catalog.get("delivery")
    if not isinstance(delivery, dict):
        raise ValueError("delivery must be an object")
    _check_exact_keys(delivery, {"objective", "baseline", "resume", "principle", "decisions", "tasks"}, "delivery")
    for field in ("objective", "baseline", "resume", "principle"):
        _require_non_empty_str(delivery, field, "delivery")
    choices = _delivery_decisions(delivery, repo_root)
    features = {f["id"] for f in catalog["features"]}
    tasks = delivery["tasks"]
    if not isinstance(tasks, list) or not tasks:
        raise ValueError("delivery.tasks must be a non-empty list")
    by_id: dict[str, dict] = {}
    for index, task in enumerate(tasks):
        ctx = f"delivery.tasks[{index}]"
        if not isinstance(task, dict):
            raise ValueError(f"{ctx}: expected an object")
        fields = {"id", "title", "source", "feature", "value", "platforms", "priority",
                  "status", "requirement", "acceptance", "next"}
        _check_exact_keys(task, fields | {"dependencies", "evidence", "limits", "decisions"}, ctx)
        for field in fields:
            _require_non_empty_str(task, field, ctx)
        key = task["id"]
        if not re.fullmatch(r"M[0-9]-[A-Z][A-Z0-9-]*", key) or key in by_id:
            raise ValueError(f"{ctx}: invalid or duplicate delivery id {key!r}")
        if task["feature"] not in features:
            raise ValueError(f"{key}: unknown feature {task['feature']!r}")
        if task["status"] not in DELIVERY_STATES or not re.fullmatch("P[0-5]", task["priority"]):
            raise ValueError(f"{key}: invalid delivery status or priority")
        if not isinstance(task["limits"], str) or (task["status"] == "已阻塞" and not task["limits"].strip()):
            raise ValueError(f"{key}: specify the actual blocker in limits")
        _require_str_list(task, "dependencies", key)
        _require_str_list(task, "evidence", key, allow_empty=task["status"] not in {"已验证", "已废弃", "已被替代"})
        refs = _require_str_list(task, "decisions", key, allow_empty=False)
        if set(refs) - choices.keys() or len(refs) != len(set(refs)):
            raise ValueError(f"{key}: unknown or duplicate delivery decision")
        # Node compatibility is an opt-in SDK surface. Shipping a product
        # cannot silently shed a required decision by removing its reference.
        if key in PRODUCT_GATES and (missing := choices.keys() - {"node"} - set(refs)):
            raise ValueError(f"{key}: missing product decisions {sorted(missing)}")
        if task["status"] == "已验证":
            # A feature experiment can close within its stated scope. Product
            # gates require independent runs for every relevant target.
            if key in PRODUCT_GATES:
                for name in refs:
                    for target in PRODUCT_GATES[key]:
                        if choices[name]["targets"][target].get("verification", {}).get("level") != "production":
                            raise ValueError(f"{key}: production verification missing for {name}/{target}")
            elif task["platforms"] == "六端":
                for name in refs:
                    for target, route in choices[name]["targets"].items():
                        if route.get("verification", {}).get("scope") != target:
                            raise ValueError(f"{key}: platform verification missing for {name}/{target}")
        by_id[key] = task
    for key, task in by_id.items():
        missing = set(task["dependencies"]) - by_id.keys()
        if missing:
            raise ValueError(f"{key}: unknown delivery dependencies {sorted(missing)}")
    try:
        order = list(TopologicalSorter({k: t["dependencies"] for k, t in by_id.items()}).static_order())
    except CycleError as exc:
        raise ValueError(f"delivery dependency cycle: {exc.args[1]}") from exc
    # A P0 blocker can depend on a normally lower priority tool. Propagate the
    # priority to unfinished prerequisites, retaining the documented order for
    # ties. Alphabetic issue ids have no bearing on the rollout sequence.
    effective = {task["id"]: task["priority"] for task in tasks}
    for key in reversed(order):
        if by_id[key]["status"] in {"已废弃", "已被替代", "已阻塞"}:
            continue
        for dependency in by_id[key]["dependencies"]:
            if by_id[key]["status"] == "已验证" and by_id[dependency]["status"] != "已验证":
                raise ValueError(f"{key}: unverified dependency {dependency}")
            effective[dependency] = min(effective[key], effective[dependency])
    pending = []
    for task in tasks:
        if task["status"] in {"已验证", "已被替代", "已废弃"}:
            continue
        unmet = [key for key in task["dependencies"] if by_id[key]["status"] != "已验证"]
        pending.append({**task, "waiting_for": unmet, "effective_priority": effective[task["id"]]})
    pending.sort(key=lambda task: (task["status"] == "已阻塞" or bool(task["waiting_for"]),
                                   task["effective_priority"], task["priority"]))
    for rank, task in enumerate(pending, start=1):
        task["rank"] = rank
    return {**delivery, "tasks": pending}


def _history_target(field: str, identifier: str) -> str:
    return _HISTORY_SUCCESSORS.get(field, {}).get(identifier, identifier)


def _history_targets(record: dict, field: str) -> list[str]:
    return list(dict.fromkeys(_history_target(field, value) for value in record.get(field, [])))


def validate_catalog(catalog: dict, repo_root: Path, *, verified: _VerifiedSymbols | None = None) -> None:
    if verified is None:
        verified = set()
    if not isinstance(catalog, dict):
        raise ValueError("catalog root must be a JSON object")

    _check_allowed_keys(
        catalog,
        {"schema", "version", "domains", "components", "contracts", "features"},
        {"concepts", "history", "delivery"},
        "catalog",
    )
    if catalog["schema"] != "cavetto-docs-catalog/0.1":
        raise ValueError(f"unsupported catalog schema: {catalog['schema']!r}")
    if not isinstance(catalog["version"], str) or not VERSION_RE.match(catalog["version"]):
        raise ValueError(f"invalid catalog version: {catalog['version']!r}")

    schema_file = repo_root / "schemas" / "docs" / "0.1" / "catalog.schema.json"
    if not schema_file.is_file():
        raise ValueError(f"missing schema file: {schema_file.relative_to(repo_root)}")
    json.loads(schema_file.read_text(encoding="utf-8"))

    # 1. Domains
    domains_raw = catalog["domains"]
    if not isinstance(domains_raw, list) or not domains_raw:
        raise ValueError("catalog.domains must be a non-empty list")
    domains: dict[str, dict] = {}
    domain_slugs: set[str] = set()
    for idx, dom in enumerate(domains_raw):
        ctx = f"domains[{idx}]"
        if not isinstance(dom, dict):
            raise ValueError(f"{ctx} must be an object")
        _check_allowed_keys(dom, {"id", "slug", "name", "summary", "doc_path", "capabilities"}, {"aliases", "couplings"}, ctx)
        dom_id = _require_non_empty_str(dom, "id", ctx)
        if not DOM_ID_RE.match(dom_id):
            raise ValueError(f"{ctx}: invalid domain id {dom_id!r}")
        if dom_id in domains:
            raise ValueError(f"duplicate domain id {dom_id!r}")
        slug = _require_non_empty_str(dom, "slug", ctx)
        if not SLUG_RE.match(slug) or slug in domain_slugs:
            raise ValueError(f"{ctx}: invalid or duplicate slug {slug!r}")
        domain_slugs.add(slug)
        _require_non_empty_str(dom, "name", ctx)
        _require_non_empty_str(dom, "summary", ctx)
        doc_path = _require_non_empty_str(dom, "doc_path", ctx)
        if not (repo_root / doc_path).is_file():
            raise ValueError(f"{ctx} ({dom_id}): missing doc_path '{doc_path}'")
        caps = _require_str_list(dom, "capabilities", ctx, allow_empty=False)
        if len(set(caps)) != len(caps):
            raise ValueError(f"{ctx} ({dom_id}): duplicate capabilities")
        _optional_str_list(dom, "aliases", ctx)
        _optional_str_list(dom, "couplings", ctx)
        domains[dom_id] = dom

    # 2. Components
    components_raw = catalog["components"]
    if not isinstance(components_raw, list) or not components_raw:
        raise ValueError("catalog.components must be a non-empty list")
    components: dict[str, dict] = {}
    for idx, cmp_obj in enumerate(components_raw):
        ctx = f"components[{idx}]"
        if not isinstance(cmp_obj, dict):
            raise ValueError(f"{ctx} must be an object")
        _check_allowed_keys(
            cmp_obj,
            {"id", "name", "kind", "status", "owner_domain", "source_paths", "summary"},
            {"aliases", "code_refs"},
            ctx,
        )
        cmp_id = _require_non_empty_str(cmp_obj, "id", ctx)
        if not CMP_ID_RE.match(cmp_id):
            raise ValueError(f"{ctx}: invalid component id {cmp_id!r}")
        if cmp_id in components:
            raise ValueError(f"duplicate component id {cmp_id!r}")
        _require_non_empty_str(cmp_obj, "name", ctx)
        _require_non_empty_str(cmp_obj, "summary", ctx)
        kind = _require_non_empty_str(cmp_obj, "kind", ctx)
        if kind not in CMP_KINDS:
            raise ValueError(f"{ctx} ({cmp_id}): invalid kind {kind!r}")
        status = _require_non_empty_str(cmp_obj, "status", ctx)
        if status not in CMP_STATUSES:
            raise ValueError(f"{ctx} ({cmp_id}): invalid status {status!r}")
        owner = _require_non_empty_str(cmp_obj, "owner_domain", ctx)
        if owner not in domains:
            raise ValueError(f"{ctx} ({cmp_id}): unknown owner_domain {owner!r}")
        source_paths = _require_str_list(cmp_obj, "source_paths", ctx, allow_empty=(status == "planned"))
        if status == "existing":
            for rel_path in source_paths:
                if not (repo_root / rel_path).exists():
                    raise ValueError(f"{ctx} ({cmp_id}): missing source_path '{rel_path}'")
        _optional_str_list(cmp_obj, "aliases", ctx)
        for ref in _optional_str_list(cmp_obj, "code_refs", ctx):
            verify_code_ref(repo_root, ref, context=f"{ctx} ({cmp_id}).code_refs", verified=verified)
        components[cmp_id] = cmp_obj

    # 3. Contracts
    contracts_raw = catalog["contracts"]
    if not isinstance(contracts_raw, list) or not contracts_raw:
        raise ValueError("catalog.contracts must be a non-empty list")
    contracts: dict[str, dict] = {}
    for idx, ctr in enumerate(contracts_raw):
        ctx = f"contracts[{idx}]"
        if not isinstance(ctr, dict):
            raise ValueError(f"{ctx} must be an object")
        _check_allowed_keys(
            ctr,
            {"id", "name", "kind", "status", "path", "version", "summary", "owner_domain", "depends_on"},
            {"aliases", "couplings", "code_refs"},
            ctx,
        )
        ctr_id = _require_non_empty_str(ctr, "id", ctx)
        if not CTR_ID_RE.match(ctr_id):
            raise ValueError(f"{ctx}: invalid contract id {ctr_id!r}")
        if ctr_id in contracts:
            raise ValueError(f"duplicate contract id {ctr_id!r}")
        _require_non_empty_str(ctr, "name", ctx)
        _require_non_empty_str(ctr, "version", ctx)
        _require_non_empty_str(ctr, "summary", ctx)
        kind = _require_non_empty_str(ctr, "kind", ctx)
        if kind not in CTR_KINDS:
            raise ValueError(f"{ctx} ({ctr_id}): invalid kind {kind!r}")
        status = _require_non_empty_str(ctr, "status", ctx)
        if status not in CTR_STATUSES:
            raise ValueError(f"{ctx} ({ctr_id}): invalid status {status!r}")
        ctr_path = _require_non_empty_str(ctr, "path", ctx)
        if not (repo_root / ctr_path).exists():
            raise ValueError(f"{ctx} ({ctr_id}): missing contract path '{ctr_path}'")
        owner = _require_non_empty_str(ctr, "owner_domain", ctx)
        if owner not in domains:
            raise ValueError(f"{ctx} ({ctr_id}): unknown owner_domain {owner!r}")
        dependencies = _require_str_list(ctr, "depends_on", ctx)
        if len(set(dependencies)) != len(dependencies):
            raise ValueError(f"{ctx} ({ctr_id}): duplicate contract dependencies")
        _optional_str_list(ctr, "aliases", ctx)
        _optional_str_list(ctr, "couplings", ctx)
        for ref in _optional_str_list(ctr, "code_refs", ctx):
            verify_code_ref(repo_root, ref, context=f"{ctx} ({ctr_id}).code_refs", verified=verified)
        contracts[ctr_id] = ctr

    # Contract dependencies are direct design dependencies, not all cross-references.
    # A coupled pair of contracts may legitimately reference each other; queries
    # return only direct edges, so no graph traversal or cycle prohibition is needed.
    for ctr_id, ctr in contracts.items():
        for dep in ctr["depends_on"]:
            if dep == ctr_id or dep not in contracts:
                raise ValueError(f"{ctr_id}: invalid contract dependency {dep!r}")
            if ctr["status"] != "draft" and contracts[dep]["status"] == "draft":
                raise ValueError(f"{ctr_id}: active contract depends on draft {dep!r}")

    # 4. Features
    features_raw = catalog["features"]
    if not isinstance(features_raw, list) or not features_raw:
        raise ValueError("catalog.features must be a non-empty list")
    features: dict[str, dict] = {}
    for idx, ftr in enumerate(features_raw):
        ctx = f"features[{idx}]"
        if not isinstance(ftr, dict):
            raise ValueError(f"{ctx} must be an object")
        _check_allowed_keys(
            ftr,
            {
                "id",
                "title",
                "domain",
                "capability",
                "summary",
                "complexity",
                "status",
                "spec_path",
                "phase_refs",
                "relations",
                "implemented_by",
                "contracts",
                "verified_by",
                "evidence",
                "platforms",
            },
            {"aliases", "couplings", "code_refs"},
            ctx,
        )
        ftr_id = _require_non_empty_str(ftr, "id", ctx)
        if not FTR_ID_RE.match(ftr_id):
            raise ValueError(f"{ctx}: invalid feature id {ftr_id!r}")
        if ftr_id in features:
            raise ValueError(f"duplicate feature id {ftr_id!r}")
        _require_non_empty_str(ftr, "title", ctx)
        _require_non_empty_str(ftr, "summary", ctx)
        _require_non_empty_str(ftr, "platforms", ctx)
        dom_id = _require_non_empty_str(ftr, "domain", ctx)
        if dom_id not in domains:
            raise ValueError(f"{ctx} ({ftr_id}): unknown domain {dom_id!r}")
        expected_prefix = f"FTR-{dom_id.split('-')[1]}-"
        if not ftr_id.startswith(expected_prefix):
            raise ValueError(f"{ctx} ({ftr_id}): id prefix must match domain {dom_id!r} ({expected_prefix}*)")
        capability = _require_non_empty_str(ftr, "capability", ctx)
        if capability not in domains[dom_id]["capabilities"]:
            raise ValueError(
                f"{ctx} ({ftr_id}): capability {capability!r} is not listed in domain {dom_id!r}"
            )
        complexity = _require_non_empty_str(ftr, "complexity", ctx)
        if complexity not in COMPLEXITIES:
            raise ValueError(f"{ctx} ({ftr_id}): invalid complexity {complexity!r}")

        status = ftr["status"]
        if not isinstance(status, dict):
            raise ValueError(f"{ctx} ({ftr_id}): 'status' must be an object")
        _check_exact_keys(status, {"decision", "development", "verification"}, f"{ctx}.status")
        decision = _require_non_empty_str(status, "decision", f"{ctx}.status")
        development = _require_non_empty_str(status, "development", f"{ctx}.status")
        verification = _require_non_empty_str(status, "verification", f"{ctx}.status")
        if decision not in DECISION_STATUSES:
            raise ValueError(f"{ctx} ({ftr_id}): invalid decision status {decision!r}")
        if development not in DEVELOPMENT_STATUSES:
            raise ValueError(f"{ctx} ({ftr_id}): invalid development status {development!r}")
        if verification not in VERIFICATION_STATUSES:
            raise ValueError(f"{ctx} ({ftr_id}): invalid verification status {verification!r}")

        spec_path = ftr["spec_path"]
        if spec_path is not None:
            if not isinstance(spec_path, str) or not spec_path.strip():
                raise ValueError(f"{ctx} ({ftr_id}): spec_path must be a non-empty string or null")
            if not (repo_root / spec_path).is_file():
                raise ValueError(f"{ctx} ({ftr_id}): missing spec_path '{spec_path}'")

        _require_str_list(ftr, "phase_refs", ctx, allow_empty=True)
        impl_ids = _require_str_list(ftr, "implemented_by", ctx, allow_empty=True)
        for cid in impl_ids:
            if cid not in components:
                raise ValueError(f"{ctx} ({ftr_id}): unknown component {cid!r} in implemented_by")
        ctr_ids = _require_str_list(ftr, "contracts", ctx, allow_empty=True)
        for ctr_id in ctr_ids:
            if ctr_id not in contracts:
                raise ValueError(f"{ctx} ({ftr_id}): unknown contract {ctr_id!r} in contracts")

        verified_by = _require_str_list(ftr, "verified_by", ctx, allow_empty=True)
        for vb in verified_by:
            try:
                verify_code_ref(repo_root, vb, context=f"{ctx} ({ftr_id}).verified_by", verified=verified)
            except ValueError as exc:
                if "missing target" in str(exc):
                    raise ValueError(f"{ctx} ({ftr_id}): missing verified_by target '{vb}'") from exc
                raise
        _optional_str_list(ftr, "aliases", ctx)
        _optional_str_list(ftr, "couplings", ctx)
        for ref in _optional_str_list(ftr, "code_refs", ctx):
            verify_code_ref(repo_root, ref, context=f"{ctx} ({ftr_id}).code_refs", verified=verified)
        evidence = _require_str_list(ftr, "evidence", ctx, allow_empty=True)

        # Status invariants
        if development == "implemented":
            existing_impls = [cid for cid in impl_ids if components[cid]["status"] == "existing"]
            if not existing_impls:
                raise ValueError(
                    f"{ctx} ({ftr_id}): development='implemented' requires at least one existing component in implemented_by"
                )
        if verification == "verified":
            if development != "implemented":
                raise ValueError(
                    f"{ctx} ({ftr_id}): verification='verified' requires development='implemented'"
                )
            if not verified_by or not evidence:
                raise ValueError(
                    f"{ctx} ({ftr_id}): verification='verified' requires non-empty verified_by and evidence"
                )
        if verification == "partial":
            if development not in {"in_progress", "implemented"} or not verified_by:
                raise ValueError(
                    f"{ctx} ({ftr_id}): verification='partial' requires development in ('in_progress', 'implemented') and non-empty verified_by"
                )

        features[ftr_id] = ftr

    # 5. Feature relations & DAG check
    for ftr_id, ftr in features.items():
        rels = ftr["relations"]
        if not isinstance(rels, dict):
            raise ValueError(f"{ftr_id}: relations must be an object")
        _check_exact_keys(rels, set(RELATION_KEYS), f"{ftr_id}.relations")
        for rel_key in RELATION_KEYS:
            targets = _require_str_list(rels, rel_key, f"{ftr_id}.relations")
            if len(set(targets)) != len(targets):
                raise ValueError(f"{ftr_id}.relations.{rel_key}: duplicate feature references")
            for target_id in targets:
                if target_id == ftr_id:
                    raise ValueError(f"{ftr_id}.relations.{rel_key}: self-reference is not allowed")
                if target_id not in features:
                    raise ValueError(f"{ftr_id}.relations.{rel_key}: unknown feature {target_id!r}")

    # Symmetry invariant: depends_on <-> enables
    for ftr_id, ftr in features.items():
        for dep in ftr["relations"]["depends_on"]:
            if ftr["status"]["decision"] != "deprecated" and features[dep]["status"]["decision"] == "deprecated":
                raise ValueError(f"{ftr_id} depends on deprecated feature {dep}")
            if ftr_id not in features[dep]["relations"]["enables"]:
                raise ValueError(
                    f"{ftr_id}.relations.depends_on references {dep!r}, but {dep}.relations.enables is missing {ftr_id!r}"
                )
        for en in ftr["relations"]["enables"]:
            if ftr_id not in features[en]["relations"]["depends_on"]:
                raise ValueError(
                    f"{ftr_id}.relations.enables references {en!r}, but {en}.relations.depends_on is missing {ftr_id!r}"
                )

    # Cycle detection on depends_on
    state: dict[str, int] = {}  # 0/absent=unvisited, 1=visiting, 2=done

    def _visit(node: str, trail: list[str]) -> None:
        cur = state.get(node, 0)
        if cur == 1:
            cycle_start = trail.index(node)
            cycle = " -> ".join(trail[cycle_start:] + [node])
            raise ValueError(f"dependency cycle detected in depends_on: {cycle}")
        if cur == 2:
            return
        state[node] = 1
        for dep in features[node]["relations"]["depends_on"]:
            _visit(dep, trail + [node])
        state[node] = 2

    for ftr_id in features:
        _visit(ftr_id, [])

    if "delivery" in catalog:
        delivery_queue(catalog, repo_root)

    # 6. Concepts (optional in test fixtures, full dictionary in repo catalog)
    concepts_raw = catalog.get("concepts", [])
    if not isinstance(concepts_raw, list):
        raise ValueError("catalog.concepts must be a list")
    concepts: dict[str, dict] = {}
    for idx, con in enumerate(concepts_raw):
        ctx = f"concepts[{idx}]"
        if not isinstance(con, dict):
            raise ValueError(f"{ctx} must be an object")
        _check_allowed_keys(
            con,
            {
                "id",
                "name",
                "aliases",
                "summary",
                "canonical_doc",
                "domain",
                "features",
                "contracts",
                "components",
                "code_refs",
                "verified_by",
            },
            {"match_terms", "couplings"},
            ctx,
        )
        con_id = _require_non_empty_str(con, "id", ctx)
        if not CON_ID_RE.match(con_id):
            raise ValueError(f"{ctx}: invalid concept id {con_id!r}")
        if con_id in concepts:
            raise ValueError(f"duplicate concept id {con_id!r}")
        _require_non_empty_str(con, "name", ctx)
        _require_str_list(con, "aliases", ctx, allow_empty=False)
        _optional_str_list(con, "match_terms", ctx)
        _require_non_empty_str(con, "summary", ctx)
        canonical_doc = _require_non_empty_str(con, "canonical_doc", ctx)
        verify_code_ref(repo_root, canonical_doc, context=f"{ctx} ({con_id}).canonical_doc", verified=verified)
        dom_id = _require_non_empty_str(con, "domain", ctx)
        if dom_id not in domains:
            raise ValueError(f"{ctx} ({con_id}): unknown domain {dom_id!r}")
        for fid in _require_str_list(con, "features", ctx, allow_empty=True):
            if fid not in features:
                raise ValueError(f"{ctx} ({con_id}): unknown feature {fid!r}")
        for cid in _require_str_list(con, "contracts", ctx, allow_empty=True):
            if cid not in contracts:
                raise ValueError(f"{ctx} ({con_id}): unknown contract {cid!r}")
        for cmp_id in _require_str_list(con, "components", ctx, allow_empty=True):
            if cmp_id not in components:
                raise ValueError(f"{ctx} ({con_id}): unknown component {cmp_id!r}")
        for ref in _require_str_list(con, "code_refs", ctx, allow_empty=False):
            verify_code_ref(repo_root, ref, context=f"{ctx} ({con_id}).code_refs", verified=verified)
        for vb in _require_str_list(con, "verified_by", ctx, allow_empty=True):
            verify_code_ref(repo_root, vb, context=f"{ctx} ({con_id}).verified_by", verified=verified)
        _optional_str_list(con, "couplings", ctx)
        concepts[con_id] = con

    if concepts:
        covered_doms = {c["domain"] for c in concepts.values()}
        covered_ftrs = {fid for c in concepts.values() for fid in c["features"]}
        covered_ctrs = {cid for c in concepts.values() for cid in c["contracts"]}
        covered_cmps = {cid for c in concepts.values() for cid in c["components"]}
        covered_specs = {_strip_anchor(c["canonical_doc"]) for c in concepts.values()}

        uncovered_doms = sorted(set(domains) - covered_doms)
        if uncovered_doms:
            raise ValueError(f"domains not covered by any concept (CON-*): {uncovered_doms}")
        active_ftr_ids = {fid for fid, f in features.items() if f["status"]["decision"] != "deprecated"}
        uncovered_ftrs = sorted(active_ftr_ids - covered_ftrs)
        if uncovered_ftrs:
            raise ValueError(f"active features not covered by any concept (CON-*): {uncovered_ftrs}")
        uncovered_ctrs = sorted(set(contracts) - covered_ctrs)
        if uncovered_ctrs:
            raise ValueError(f"contracts not covered by any concept (CON-*): {uncovered_ctrs}")
        uncovered_cmps = sorted(set(components) - covered_cmps)
        if uncovered_cmps:
            raise ValueError(f"components not covered by any concept (CON-*): {uncovered_cmps}")

        specs_dir = repo_root / "docs" / "specs"
        if specs_dir.is_dir():
            spec_files = {p.relative_to(repo_root).as_posix() for p in specs_dir.glob("*.md")}
            uncovered_specs = sorted(spec_files - covered_specs)
            if uncovered_specs:
                raise ValueError(f"docs/specs/*.md not registered as canonical_doc of any concept: {uncovered_specs}")

    # 7. PR & Commit History (optional in catalog, validated strictly when present)
    history_raw = catalog.get("history", [])
    if not isinstance(history_raw, list):
        raise ValueError("catalog.history must be a list when present")
    history_ids: set[str] = set()
    commits_to_verify: list[tuple[str, str, str]] = []
    for idx, hist in enumerate(history_raw):
        ctx = f"history[{idx}]"
        if not isinstance(hist, dict):
            raise ValueError(f"{ctx} must be an object")
        _check_allowed_keys(
            hist,
            {"id", "kind", "commit", "title", "url", "domains", "concepts", "features", "contracts", "components", "paths"},
            {"pr_number", "merged_at"},
            ctx,
        )
        hist_id = _require_non_empty_str(hist, "id", ctx)
        if not HIST_ID_RE.match(hist_id):
            raise ValueError(f"{ctx}: invalid history id {hist_id!r}")
        if hist_id in history_ids:
            raise ValueError(f"duplicate history id {hist_id!r}")
        history_ids.add(hist_id)
        kind = _require_non_empty_str(hist, "kind", ctx)
        if kind not in HIST_KINDS:
            raise ValueError(f"{ctx} ({hist_id}): invalid kind {kind!r}")
        commit = _require_non_empty_str(hist, "commit", ctx)
        if not COMMIT_HEX_RE.match(commit):
            raise ValueError(f"{ctx} ({hist_id}): invalid commit SHA {commit!r}")
        _require_non_empty_str(hist, "title", ctx)
        if "merged_at" in hist:
            _require_non_empty_str(hist, "merged_at", ctx)
        url = _require_non_empty_str(hist, "url", ctx)
        if not HIST_URL_RE.match(url):
            raise ValueError(f"{ctx} ({hist_id}): invalid url {url!r}")
        if kind == "pr":
            if "pr_number" not in hist:
                raise ValueError(f"{ctx} ({hist_id}): pr_number is required when kind == 'pr'")
            pr_num = hist["pr_number"]
            if not isinstance(pr_num, int) or isinstance(pr_num, bool) or pr_num < 1:
                raise ValueError(f"{ctx} ({hist_id}): invalid pr_number {pr_num!r}")
            if hist_id != f"PR#{pr_num}":
                raise ValueError(f"{ctx} ({hist_id}): pr_number {pr_num} mismatches id")
            if not url.endswith(f"/pull/{pr_num}"):
                raise ValueError(f"{ctx} ({hist_id}): url {url!r} mismatches PR#{pr_num}")
        else:
            if "pr_number" in hist:
                raise ValueError(f"{ctx} ({hist_id}): pr_number is not allowed when kind == 'commit'")
            if not hist_id.startswith("COMMIT#"):
                raise ValueError(f"{ctx} ({hist_id}): kind 'commit' requires COMMIT# id")
            short_sha = hist_id.split("#", 1)[1]
            if not commit.startswith(short_sha):
                raise ValueError(f"{ctx} ({hist_id}): commit {commit!r} mismatches id prefix {short_sha!r}")
            if not (url.endswith(f"/commit/{commit}") or url.endswith(f"/commit/{short_sha}")):
                raise ValueError(f"{ctx} ({hist_id}): url {url!r} mismatches commit {commit!r}")

        for dom_id in _require_str_list(hist, "domains", ctx, allow_empty=True):
            if dom_id not in domains:
                raise ValueError(f"{ctx} ({hist_id}): unknown domain {dom_id!r}")
        for con_id in _require_str_list(hist, "concepts", ctx, allow_empty=True):
            if not CON_ID_RE.match(con_id) or (concepts and _history_target("concepts", con_id) not in concepts):
                raise ValueError(f"{ctx} ({hist_id}): unknown concept {con_id!r}")
        for fid in _require_str_list(hist, "features", ctx, allow_empty=True):
            if fid not in features:
                raise ValueError(f"{ctx} ({hist_id}): unknown feature {fid!r}")
        for cid in _require_str_list(hist, "contracts", ctx, allow_empty=True):
            if _history_target("contracts", cid) not in contracts:
                raise ValueError(f"{ctx} ({hist_id}): unknown contract {cid!r}")
        for cmp_id in _require_str_list(hist, "components", ctx, allow_empty=True):
            if cmp_id not in components:
                raise ValueError(f"{ctx} ({hist_id}): unknown component {cmp_id!r}")
        _require_str_list(hist, "paths", ctx, allow_empty=True)
        commits_to_verify.append((ctx, hist_id, commit))

    if commits_to_verify and (repo_root / ".git").exists():
        shallow_proc = subprocess.run(
            ["git", "-C", str(repo_root), "rev-parse", "--is-shallow-repository"],
            capture_output=True,
            text=True,
            check=False,
        )
        is_shallow = shallow_proc.returncode == 0 and shallow_proc.stdout.strip() == "true"
        batch_input = "\n".join(c for _, _, c in commits_to_verify) + "\n"
        cat_proc = subprocess.run(
            ["git", "-C", str(repo_root), "cat-file", "--batch-check=%(objecttype)"],
            input=batch_input,
            capture_output=True,
            text=True,
            check=False,
        )
        if cat_proc.returncode == 0:
            lines = cat_proc.stdout.splitlines()
            if len(lines) == len(commits_to_verify):
                for (ctx, hist_id, commit), status in zip(commits_to_verify, lines):
                    status = status.strip()
                    if status == "commit":
                        continue
                    if is_shallow and status.endswith(" missing"):
                        continue
                    raise ValueError(f"{ctx} ({hist_id}): git commit {commit!r} resolved as {status!r}")

    check_retired_engine_naming(catalog)


# Engines and artifacts that have been replaced. They may still appear in
# deprecated records and historical evidence, but an `existing` component or an
# accepted feature/contract that still presents one as its current
# implementation makes the catalog lie about what ships.
RETIRED_ENGINE_NAMES = ("Hermes", "HBC")

# Accepted records that may still name a retired engine on purpose, with the
# reason recorded next to the waiver. `evidence` and `verified_by` are never
# scanned: they keep historical provenance.
RETIRED_ENGINE_WAIVERS = {
    "FTR-FRM-010": "summary names Hermes only as the engine being retired after replacement gates",
    "CTR-BROWSER-BENCH-V1": "legacy benchmark schema wording, pending separate decision",
}


def check_retired_engine_naming(catalog: dict) -> None:
    offenders: list[str] = []

    def scan(record_id: str, fields: tuple[str, ...], record: dict) -> None:
        if record_id in RETIRED_ENGINE_WAIVERS:
            return
        for field in fields:
            text = record.get(field) or ""
            lowered = text.lower()
            for retired in RETIRED_ENGINE_NAMES:
                if retired.lower() in lowered:
                    offenders.append(f"{record_id}.{field} still names retired engine {retired!r}")
                    break

    for comp in catalog["components"]:
        if comp.get("status") != "existing":
            continue
        scan(comp["id"], ("name", "summary"), comp)

    for ftr in catalog["features"]:
        status = ftr.get("status") or {}
        if status.get("decision") != "accepted":
            continue
        scan(ftr["id"], ("title", "capability", "summary", "platforms"), ftr)

    for ctr in catalog["contracts"]:
        if ctr.get("status") not in ("active", "accepted"):
            continue
        scan(ctr["id"], ("name", "summary"), ctr)

    if offenders:
        raise ValueError(
            "existing components and accepted records must describe the engine that ships; "
            "move replaced Hermes/HBC wording to deprecated records, historical evidence, or a recorded waiver:\n  "
            + "\n  ".join(offenders)
        )


def _markdown_link_targets(line: str):
    """Yield inline link destinations, excluding literal Markdown in code spans."""
    if "](" not in line:
        return
    code_spans = tuple(
        match.span()
        for match in re.finditer(r"(?<!`)(`+)(?!`).*?(?<!`)\1(?!`)", line)
    )
    for match in MD_LINK_RE.finditer(line):
        if any(start <= match.start() < end or start <= match.start(1) < end
               for start, end in code_spans):
            continue
        target = match.group(1).strip()
        # CommonMark angle-delimited destinations may contain spaces/parentheses.
        if target.startswith("<"):
            target = target[1:].split(">", 1)[0]
        else:
            target = re.sub(r"""\s+["'][^"']*["']$""", "", target)
        if target:
            yield target


def _is_external_markdown_target(target: str) -> bool:
    # zed:// is a documented application deep link; FTP is an external resource.
    return target.startswith(("#", "http://", "https://", "mailto:", "ftp://", "zed://"))


def check_markdown_links(
    repo_root: Path, markdown_files: list[Path], *, verified: _VerifiedSymbols | None = None,
) -> None:
    if verified is None:
        verified = set()
    repo_resolved = repo_root.resolve()
    resolved_paths: dict[Path, Path] = {}
    for md_file in markdown_files:
        if not md_file.is_file():
            raise ValueError(f"missing markdown file for link check: {md_file.relative_to(repo_root)}")
        text = md_file.read_text(encoding="utf-8")
        # Ignore fenced code blocks
        in_fence = False
        for line_no, line in enumerate(text.splitlines(), start=1):
            stripped = line.strip()
            if stripped.startswith("```") or stripped.startswith("~~~"):
                in_fence = not in_fence
                continue
            if in_fence:
                continue
            for target in _markdown_link_targets(line):
                if _is_external_markdown_target(target):
                    continue
                target_path, sep, symbol = _split_ref(target)
                target_path = target_path.split("?", 1)[0]
                if not target_path:
                    continue
                path = md_file.parent / target_path
                if path not in resolved_paths:
                    resolved_paths[path] = path.resolve()
                resolved = resolved_paths[path]
                try:
                    rel_target = resolved.relative_to(repo_resolved)
                except ValueError as exc:
                    raise ValueError(
                        f"{md_file.relative_to(repo_root)}:{line_no}: link escapes repo root: {target}"
                    ) from exc
                if not resolved.exists():
                    raise ValueError(
                        f"{md_file.relative_to(repo_root)}:{line_no}: broken link target '{target}'"
                    )
                if sep is not None and symbol is not None and resolved.suffix.lower() in CODE_SYMBOL_SUFFIXES:
                    if sep == "#" and re.match(r"^L\d+(-L\d+)?$", symbol):
                        continue
                    verify_code_ref(
                        repo_root,
                        f"{rel_target.as_posix()}{sep}{symbol}",
                        context=f"{md_file.relative_to(repo_root)}:{line_no}",
                        verified=verified,
                    )


ACTIVE_CITATION_SKIP_FILES = {
    "docs/product/feature-catalog.md",
    "docs/specs/node-api-ledger.md",
    "docs/ui-kit/COMPONENT_CATALOG.md",
    "docs/ui-kit/UPSTREAM_BASELINE.md",
}


def _is_active_citation_doc(rel_posix: str) -> bool:
    if rel_posix in ACTIVE_CITATION_SKIP_FILES:
        return False
    if rel_posix == "docs/ARCHITECTURE_MAP.zh-CN.md":
        return True
    if rel_posix.startswith("docs/specs/"):
        return True
    if rel_posix.startswith("docs/product/domains/"):
        return True
    if rel_posix.startswith("docs/product/features/"):
        # Deprecated Hermes historical feature specs do not participate in active citation gating
        return not Path(rel_posix).name.startswith("FTR-FRM-00")
    if rel_posix.startswith(("docs/design-system/", "docs/ui-kit/")):
        return True
    return False


def check_inline_concept_citations(repo_root: Path, catalog: dict, markdown_files: list[Path]) -> int:
    """Verify active docs do not mention registered core concept terms without citing at least one linked reference."""
    concepts = catalog.get("concepts") or []
    if not concepts:
        return 0
    domains = {d["id"]: d for d in catalog["domains"]}
    contracts = {c["id"]: c for c in catalog["contracts"]}
    components = {c["id"]: c for c in catalog["components"]}
    features = {f["id"]: f for f in catalog["features"]}

    repo_resolved = repo_root.resolve()
    concept_rules: list[tuple[dict, list[str], set[str]]] = []
    for con in concepts:
        terms = [t for t in con.get("match_terms", []) if t.strip()]
        if not terms:
            continue
        targets: set[str] = {_strip_anchor(con["canonical_doc"])}
        targets.update(_strip_anchor(r) for r in con.get("code_refs", []))
        targets.update(_strip_anchor(v) for v in con.get("verified_by", []))
        for cid in con.get("contracts", []):
            targets.add(contracts[cid]["path"])
        for fid in con.get("features", []):
            sp = features[fid].get("spec_path")
            if sp:
                targets.add(sp)
        concept_rules.append((con, terms, {t for t in targets if t}))

    if not concept_rules:
        return 0

    checked_docs = 0
    missing: list[str] = []
    for md_file in markdown_files:
        rel_posix = md_file.resolve().relative_to(repo_resolved).as_posix()
        if not _is_active_citation_doc(rel_posix):
            continue
        checked_docs += 1
        text = md_file.read_text(encoding="utf-8")
        # Collect resolved link targets (and code/doc targets) present in this doc
        linked_paths: set[str] = set()
        prose_lines: list[str] = []
        in_fence = False
        for line in text.splitlines():
            stripped = line.strip()
            if stripped.startswith("```") or stripped.startswith("~~~"):
                in_fence = not in_fence
                continue
            if in_fence:
                continue
            for target in _markdown_link_targets(line):
                if _is_external_markdown_target(target):
                    continue
                target_path, _, _ = _split_ref(target)
                target_path = target_path.split("?", 1)[0]
                if not target_path:
                    continue
                resolved = (md_file.parent / target_path).resolve()
                try:
                    linked_paths.add(resolved.relative_to(repo_resolved).as_posix())
                except ValueError:
                    pass
            # Skip headings when checking prose mentions; keep backticks so unlinked code names are caught
            if stripped.startswith("#"):
                continue
            # Strip URLs inside markdown links so URL substrings don't trigger match_terms
            prose_lines.append(re.sub(r"\[([^\]]*)\]\([^)]+\)", r"\1", line))
        prose = "\n".join(prose_lines)

        for con, terms, targets in concept_rules:
            # In a concept's canonical doc, require linking to at least one code/feature/contract/test target (not just self-path)
            effective_targets = targets - {rel_posix} if _strip_anchor(con["canonical_doc"]) == rel_posix else targets
            if not effective_targets:
                effective_targets = targets
            hit_term = None
            for term in terms:
                if term.isascii() and re.fullmatch(r"[A-Za-z0-9_.-]+", term):
                    if re.search(rf"(?<![A-Za-z0-9_]){re.escape(term)}(?![A-Za-z0-9_])", prose):
                        hit_term = term
                        break
                elif term in prose:
                    hit_term = term
                    break
            if hit_term and not (linked_paths & effective_targets):
                missing.append(
                    f"{rel_posix}: mentions concept {con['id']} ({hit_term!r}) without linking any reference in {sorted(effective_targets)[:4]}"
                )

    if missing:
        raise ValueError("uncited core concept mentions in active docs:\n  " + "\n  ".join(missing))
    return checked_docs


CODE_SPEC_LINE_RE = re.compile(r"^\s*(?://!?|///?|/\*+|\*)\s*Spec:\s*(.+)$")
CODE_DOC_PATH_RE = re.compile(r"\b(docs/(?:specs|product|design-system|ui-kit)/[A-Za-z0-9_./-]+\.md|docs/ARCHITECTURE_MAP\.zh-CN\.md)\b")
CODE_SPEC_ID_RE = re.compile(r"\b(CON-[A-Z0-9-]+|CTR-[A-Z0-9.-]+|FTR-[A-Z]{3}-\d{3})\b")
CODE_COMMENT_PREFIX_RE = re.compile(r"^\s*(?://!?|///?|/\*+|\*)")
CODE_SOURCE_EXTS = {".rs", ".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs"}


def _extract_spec_citations_from_code(text: str) -> tuple[list[str], list[str]]:
    """Extract repo doc paths and catalog IDs from `Spec:` comments in source files."""
    docs: list[str] = []
    ids: list[str] = []
    seen_docs: set[str] = set()
    seen_ids: set[str] = set()
    for line in text.splitlines():
        m = CODE_SPEC_LINE_RE.match(line)
        if not m:
            continue
        body = m.group(1)
        for dm in CODE_DOC_PATH_RE.finditer(body):
            doc = dm.group(1)
            if doc not in seen_docs:
                seen_docs.add(doc)
                docs.append(doc)
        for im in CODE_SPEC_ID_RE.finditer(body):
            ref_id = im.group(1)
            if ref_id not in seen_ids:
                seen_ids.add(ref_id)
                ids.append(ref_id)
    return docs, ids


def _prefer_ts_entry(unit_dir: Path, cand: Path) -> Path:
    if cand.suffix in (".js", ".jsx", ".mjs"):
        for ext in (".ts", ".tsx"):
            ts_sibling = cand.with_suffix(ext)
            if ts_sibling.is_file():
                return ts_sibling
            src_ts = unit_dir / "src" / (cand.stem + ext)
            if src_ts.is_file():
                return src_ts
    return cand


def _unit_entry_files(repo_root: Path, unit: dict, policy: dict) -> list[Path]:
    unit_dir = repo_root / unit["dir"]
    if unit["kind"] == "rust":
        entries = [unit_dir / cand for cand in ("src/lib.rs", "src/main.rs") if (unit_dir / cand).is_file()]
        if not entries:
            raise ValueError(f"{unit['manifest']}: missing src/lib.rs or src/main.rs entry file")
        return entries

    pkg = json.loads((unit_dir / "package.json").read_text(encoding="utf-8"))
    entries: list[Path] = []
    main_rel = pkg.get("main")
    if isinstance(main_rel, str) and main_rel.strip():
        cand = unit_dir / main_rel.strip().lstrip("./")
        if cand.is_file():
            resolved = _prefer_ts_entry(unit_dir, cand)
            if resolved not in entries:
                entries.append(resolved)
    public_entries = policy.get("js_public_entries", {}).get(unit["name"], [])
    for rel in public_entries:
        cand = unit_dir / rel.lstrip("./")
        if cand.is_file():
            resolved = _prefer_ts_entry(unit_dir, cand)
            if resolved not in entries:
                entries.append(resolved)
    if not entries:
        for fallback in ("app.tsx", "App.tsx", "App.jsx", "src/index.ts", "src/index.js", "index.ts", "index.js"):
            cand = unit_dir / fallback
            if cand.is_file():
                entries.append(cand)
                break
    if not entries:
        raise ValueError(f"{unit['manifest']}: could not locate primary JS/TS entry file for doc citation check")
    return entries


def check_code_doc_citations(repo_root: Path, catalog: dict, arch: dict) -> int:
    """Verify every architecture unit links specs in its manifest & entry source, and all code Spec/doc comments resolve."""
    repo_root = repo_root.resolve()
    policy = json.loads((repo_root / ARCH_POLICY_REL).read_text(encoding="utf-8"))
    valid_ids = (
        {c["id"] for c in catalog.get("concepts", [])}
        | {c["id"] for c in catalog["contracts"]}
        | {f["id"] for f in catalog["features"]}
    )
    errors: list[str] = []
    cited_entries = 0

    for unit in arch["units"]:
        specs = unit.get("specs") or []
        if not specs:
            errors.append(f"{unit['manifest']}: missing non-empty cavetto 'specs' doc reference list")
            continue
        for sp in specs:
            if not (repo_root / sp).is_file():
                errors.append(f"{unit['manifest']}: declared spec does not exist: {sp!r}")

        try:
            entry_files = _unit_entry_files(repo_root, unit, policy)
        except ValueError as exc:
            errors.append(str(exc))
            continue

        for entry in entry_files:
            rel_entry = entry.relative_to(repo_root).as_posix()
            docs, ids = _extract_spec_citations_from_code(entry.read_text(encoding="utf-8"))
            if not docs:
                errors.append(
                    f"{rel_entry}: entry file missing `Spec: <docs/...md>` comment referencing unit specs {specs}"
                )
            elif not (set(docs) & set(specs)):
                errors.append(
                    f"{rel_entry}: entry Spec comment cites {docs}, none matching manifest specs {specs}"
                )
            else:
                cited_entries += 1
            for ref_id in ids:
                if ref_id not in valid_ids:
                    errors.append(f"{rel_entry}: unknown catalog ID {ref_id!r} in Spec comment")

    scanned_dirs: set[Path] = set()
    for unit in arch["units"]:
        unit_dir = (repo_root / unit["dir"]).resolve()
        if unit_dir in scanned_dirs or not unit_dir.is_dir():
            continue
        scanned_dirs.add(unit_dir)
        for src_file in sorted(unit_dir.rglob("*")):
            if not src_file.is_file() or src_file.suffix.lower() not in CODE_SOURCE_EXTS:
                continue
            rel_parts = src_file.relative_to(unit_dir).parts
            if any(part in architecture_check.JS_SCAN_PRUNE or part == "vendor" for part in rel_parts):
                continue
            rel_src = src_file.relative_to(repo_root).as_posix()
            text = src_file.read_text(encoding="utf-8")
            docs, ids = _extract_spec_citations_from_code(text)
            for doc in docs:
                if not (repo_root / doc).is_file():
                    errors.append(f"{rel_src}: Spec comment references missing doc {doc!r}")
            for ref_id in ids:
                if ref_id not in valid_ids:
                    errors.append(f"{rel_src}: Spec comment references unknown catalog ID {ref_id!r}")
            for line_no, line in enumerate(text.splitlines(), start=1):
                if CODE_COMMENT_PREFIX_RE.match(line):
                    for dm in CODE_DOC_PATH_RE.finditer(line):
                        doc = dm.group(1)
                        if not (repo_root / doc).is_file():
                            errors.append(f"{rel_src}:{line_no}: code comment references missing doc {doc!r}")

    if errors:
        raise ValueError("code-to-doc citation errors:\n  " + "\n  ".join(errors))
    return cited_entries


def _platform_choices(delivery: dict) -> list[str]:
    """Present the routes of each decision once, alongside its owning tasks."""
    lines = ["## 六端选型与验收", "", delivery["principle"], "",
             "以下路径含待实施的适配方案。运行记录只覆盖表中列出的场景。", ""]
    for name, choice in delivery["decisions"].items():
        owners = (task["id"] for task in delivery["tasks"] if name in task["decisions"])
        lines.extend([f"### {choice['title']}", "", choice["contract"], "",
                      "关联任务 " + "、".join(f"`{key}`" for key in owners), "",
                      "| 平台 | 落地路径 | 宿主适配 | 现有证据 | 未验证项 |", "| --- | --- | --- | --- | --- |"])
        for target in DELIVERY_TARGETS:
            route = choice["targets"][target]
            result = "待验证"
            if proof := route.get("verification"):
                level = "生产验收" if proof["level"] == "production" else "验证"
                refs = " ".join(f"[记录 {i}](../../{p})" for i, p in enumerate(proof["evidence"], 1))
                result = f"{proof['scope']} {level} · {proof['result']} {refs}"
            cells = (target, route["path"], route["adapter"], result, route["remaining"] or "—")
            lines.append("| " + " | ".join(c.replace("|", "\\|").replace("\n", " ") for c in cells) + " |")
        lines.append("")
    return lines


def render_feature_catalog_markdown(catalog: dict) -> str:
    domains = catalog["domains"]
    components = {c["id"]: c for c in catalog["components"]}
    contracts = {c["id"]: c for c in catalog["contracts"]}
    features = catalog["features"]
    features_by_id = {f["id"]: f for f in features}
    concepts = catalog.get("concepts", [])
    history = catalog.get("history", [])

    dev_counts = {k: 0 for k in ("implemented", "in_progress", "not_started", "blocked")}
    ver_counts = {k: 0 for k in ("verified", "partial", "not_verified", "regressed")}
    for f in features:
        dev_counts[f["status"]["development"]] += 1
        ver_counts[f["status"]["verification"]] += 1

    def _short_ref_label(ref: str) -> str:
        path_part, sep, sym = _split_ref(ref)
        name = Path(path_part).name
        return f"{name}{sep}{sym}" if sep and sym else path_part

    def _link_code_ref(ref: str) -> str:
        return f"[`{_short_ref_label(ref)}`](../../{ref})"

    def _link_feature(fid: str) -> str:
        f = features_by_id.get(fid)
        if f and f["spec_path"]:
            spec_rel = Path(f["spec_path"]).relative_to("docs/product").as_posix()
            return f"[`{fid}`]({spec_rel})"
        return f"[`{fid}`](#{fid.lower()})"

    def _link_contract(cid: str) -> str:
        c = contracts.get(cid)
        if c:
            return f"[`{cid}`](../../{c['path']})"
        return f"`{cid}`"

    def _link_component(cmp_id: str) -> str:
        return f"[`{cmp_id}`](#{cmp_id.lower()})"

    def _link_doc_from_product(doc_ref: str, label: str) -> str:
        return f"[{label}](../../{doc_ref})"

    def _history_anchor(hid: str) -> str:
        return hid.lower().replace("#", "-")

    def _link_history_short(field: str, entity_id: str, limit: int = 4) -> str:
        matches = [h for h in history if entity_id in _history_targets(h, field)]
        if not matches:
            return "—"
        links = [f"[`{h['id']}`](#{_history_anchor(h['id'])})" for h in matches[:limit]]
        if len(matches) > limit:
            links.append(f"+{len(matches) - limit}")
        return ", ".join(links)

    lines: list[str] = [
        "<!-- GENERATED FROM docs/product/catalog.json BY tools/docs_catalog.py — DO NOT EDIT -->",
        "",
        "# Cavetto — Feature Catalog",
        "",
        "This file is a read-only human summary generated from [`docs/product/catalog.json`](./catalog.json) (`cavetto-docs-catalog/0.1`).",
        "To add or update features, edit [`catalog.json`](./catalog.json) and run `python3 tools/docs_catalog.py --generate`.",
        "",
        "## Summary",
        "",
        f"- **Domains:** {len(domains)}",
        f"- **Components:** {len(components)} ({sum(1 for c in components.values() if c['status'] == 'existing')} existing, {sum(1 for c in components.values() if c['status'] == 'planned')} planned)",
        f"- **Contracts:** {len(contracts)}",
        f"- **Features:** {len(features)} total — Development: `{dev_counts['implemented']}` implemented, `{dev_counts['in_progress']}` in_progress, `{dev_counts['not_started']}` not_started, `{dev_counts['blocked']}` blocked | Verification: `{ver_counts['verified']}` verified, `{ver_counts['partial']}` partial, `{ver_counts['not_verified']}` not_verified, `{ver_counts['regressed']}` regressed",
        f"- **Concepts (名字词典):** {len(concepts)}",
        f"- **PR & Commit History:** {len(history)}",
        "",
    ]
    if "delivery" in catalog:
        lines.extend(_platform_choices(catalog["delivery"]))
    lines.extend(["## Domains & Features", ""])

    features_by_domain: dict[str, list[dict]] = {d["id"]: [] for d in domains}
    for f in features:
        features_by_domain[f["domain"]].append(f)

    for dom in domains:
        dom_doc_rel = Path(dom["doc_path"]).relative_to("docs/product").as_posix()
        lines.append(f"### <a id=\"{dom['id'].lower()}\"></a>{dom['id']} — [{dom['name']}]({dom_doc_rel})")
        lines.append("")
        lines.append(dom["summary"])
        lines.append("")
        lines.append("| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |")
        lines.append("|---|---|---|---|---|---|---|---|---|")
        for f in features_by_domain[dom["id"]]:
            st = f["status"]
            if f["spec_path"]:
                spec_rel = Path(f["spec_path"]).relative_to("docs/product").as_posix()
                spec_cell = f"[Spec]({spec_rel})"
            else:
                spec_cell = "—"
            deps = ", ".join(_link_feature(d) for d in f["relations"]["depends_on"]) or "—"
            impls = ", ".join(_link_component(c) for c in f["implemented_by"]) or "—"
            lines.append(
                f"| <a id=\"{f['id'].lower()}\"></a>{_link_feature(f['id'])} | {f['title']} | {f['capability']} | `{st['decision']}` | `{st['development']}` | `{st['verification']}` | {spec_cell} | {deps} | {impls} |"
            )
        lines.append("")

    if concepts:
        lines.extend([
            "## Concepts & Names Index (名字 → 功能 → 契约 → 模块 → 细粒度代码与测试 → PR/Commit)",
            "",
            "| Concept ID | Canonical Name & Aliases | Spec Anchor | Features | Contracts | Components | Code Symbols | Tests | PR / Commit |",
            "|---|---|---|---|---|---|---|---|---|",
        ])
        for con in concepts:
            aliases_str = ", ".join(con["aliases"])
            doc_link = _link_doc_from_product(con["canonical_doc"], Path(_strip_anchor(con["canonical_doc"])).name)
            ftrs = ", ".join(_link_feature(fid) for fid in con["features"]) or "—"
            ctrs = ", ".join(_link_contract(cid) for cid in con["contracts"]) or "—"
            cmps = ", ".join(_link_component(cid) for cid in con["components"]) or "—"
            refs = ", ".join(_link_code_ref(r) for r in con["code_refs"]) or "—"
            tests = ", ".join(_link_code_ref(v) for v in con["verified_by"]) or "—"
            hist = _link_history_short("concepts", con["id"])
            lines.append(
                f"| <a id=\"{con['id'].lower()}\"></a>`{con['id']}` | **{con['name']}** ({aliases_str}) | {doc_link} | {ftrs} | {ctrs} | {cmps} | {refs} | {tests} | {hist} |"
            )
        lines.append("")

    lines.extend([
        "## Traceability Matrix (Name / Alias → Feature → Module → Code Symbols & Tests → PR/Commit)",
        "",
        "| Feature ID | Names & Aliases | Contracts | Components | Code Symbols (`code_refs`) | Tests (`verified_by`) | PR / Commit |",
        "|---|---|---|---|---|---|---|",
    ])
    for f in features:
        if f["status"]["decision"] == "deprecated":
            continue
        aliases = ", ".join(f.get("aliases", [])) or "—"
        ctrs = ", ".join(_link_contract(c) for c in f["contracts"]) or "—"
        impls = ", ".join(_link_component(c) for c in f["implemented_by"]) or "—"
        raw_refs = list(f.get("code_refs", []))
        raw_vbs = list(f.get("verified_by", []))
        for con in concepts:
            if f["id"] in con["features"]:
                for r in con["code_refs"]:
                    if r not in raw_refs:
                        raw_refs.append(r)
                for v in con["verified_by"]:
                    if v not in raw_vbs:
                        raw_vbs.append(v)
        refs = ", ".join(_link_code_ref(r) for r in raw_refs) or "—"
        vbs = ", ".join(_link_code_ref(v) for v in raw_vbs) or "—"
        hist = _link_history_short("features", f["id"])
        lines.append(f"| {_link_feature(f['id'])} | {aliases} | {ctrs} | {impls} | {refs} | {vbs} | {hist} |")

    lines.extend([
        "",
        "## Components",
        "",
        "| Component ID | Name | Kind | Status | Owner | Source Paths | Code Symbols |",
        "|---|---|---|---|---|---|---|",
    ])
    for cmp_obj in catalog["components"]:
        paths = ", ".join(_link_code_ref(p) for p in cmp_obj["source_paths"]) or "—"
        refs = ", ".join(_link_code_ref(r) for r in cmp_obj.get("code_refs", [])) or "—"
        owner_link = f"[`{cmp_obj['owner_domain']}`](#{cmp_obj['owner_domain'].lower()})"
        lines.append(
            f"| <a id=\"{cmp_obj['id'].lower()}\"></a>`{cmp_obj['id']}` | {cmp_obj['name']} | `{cmp_obj['kind']}` | `{cmp_obj['status']}` | {owner_link} | {paths} | {refs} |"
        )

    lines.extend([
        "",
        "## Contracts & Schemas",
        "",
        "| Contract ID | Name | Kind | Status | Version | Owner | Direct dependencies | Path | Code Symbols |",
        "|---|---|---|---|---|---|---|---|---|",
    ])
    for ctr in catalog["contracts"]:
        ctr_rel = Path(ctr["path"]).as_posix()
        deps = ", ".join(_link_contract(dep) for dep in ctr["depends_on"]) or "—"
        owner_link = f"[`{ctr['owner_domain']}`](#{ctr['owner_domain'].lower()})"
        path_link = f"[`{ctr_rel}`](../../{ctr_rel})"
        refs = ", ".join(_link_code_ref(r) for r in ctr.get("code_refs", [])) or "—"
        lines.append(
            f"| <a id=\"{ctr['id'].lower()}\"></a>`{ctr['id']}` | {ctr['name']} | `{ctr['kind']}` | `{ctr['status']}` | `{ctr['version']}` | {owner_link} | {deps} | {path_link} | {refs} |"
        )

    if history:
        lines.extend([
            "",
            "## PR & Commit History Index (PR / Commit → 概念 → 功能 → 模块)",
            "",
            "历史条目保留当时的标识、版本和路径。已替换的概念链接到现行职责，原始证据只适用于对应提交。",
            "",
            "| ID | Commit | Date | Title | Concepts | Features | Components | Key Paths |",
            "|---|---|---|---|---|---|---|---|",
        ])
        for h in history:
            hid_anchor = _history_anchor(h["id"])
            id_link = f"<a id=\"{hid_anchor}\"></a>[`{h['id']}`]({h['url']})"
            sha_short = h["commit"][:7]
            date_str = h.get("merged_at", "—")[:10]
            title_escaped = h["title"].replace("|", "\\|")
            cons = ", ".join(
                f"[`{cid}`](#{_history_target('concepts', cid).lower()})" for cid in h["concepts"]
            ) or "—"
            ftrs = ", ".join(_link_feature(fid) for fid in h["features"]) or "—"
            cmps = ", ".join(_link_component(cid) for cid in h["components"]) or "—"
            paths = ", ".join(f"`{p}`" for p in h["paths"][:6]) or "—"
            if len(h["paths"]) > 6:
                paths += f", +{len(h['paths']) - 6}"
            lines.append(
                f"| {id_link} | `{sha_short}` | `{date_str}` | {title_escaped} | {cons} | {ftrs} | {cmps} | {paths} |"
            )
    lines.append("")
    return "\n".join(lines)


def _history_for_entity(history: list[dict], *, field: str, entity_id: str, limit: int | None = 15) -> list[dict]:
    hits = [
        {
            "id": h["id"],
            "kind": h["kind"],
            **({"pr_number": h["pr_number"]} if "pr_number" in h else {}),
            "commit": h["commit"],
            "title": h["title"],
            **({"merged_at": h["merged_at"]} if "merged_at" in h else {}),
            "url": h["url"],
            "paths": h["paths"],
        }
        for h in history
        if entity_id in _history_targets(h, field)
    ]
    return hits[:limit] if limit is not None else hits


def query_context(catalog: dict, entity_id: str) -> dict:
    """Return bounded navigation, not a mandatory reading list."""
    domains = {d["id"]: d for d in catalog["domains"]}
    features = {f["id"]: f for f in catalog["features"]}
    contracts = {c["id"]: c for c in catalog["contracts"]}
    components = {c["id"]: c for c in catalog["components"]}
    history = catalog.get("history", [])
    history_by_id = {h["id"]: h for h in history}

    def contract_ref(cid):
        c = contracts[cid]
        out = {k: c[k] for k in ("id", "name", "path", "status", "owner_domain")}
        if c.get("couplings"):
            out["couplings"] = c["couplings"]
        if c.get("code_refs"):
            out["code_refs"] = c["code_refs"]
        return out

    def feature_ref(fid):
        f = features[fid]
        out = {k: f[k] for k in ("id", "title", "domain", "spec_path", "status")}
        if f.get("aliases"):
            out["aliases"] = f["aliases"]
        if f.get("code_refs"):
            out["code_refs"] = f["code_refs"]
        if f.get("couplings"):
            out["couplings"] = f["couplings"]
        return out

    if entity_id in features:
        f = features[entity_id]
        return {"feature": feature_ref(entity_id), "owner": domains[f["domain"]],
                "contracts": [contract_ref(cid) for cid in f["contracts"]],
                "direct_feature_dependencies": [feature_ref(fid) for fid in f["relations"]["depends_on"]],
                "components": [components[cid] for cid in f["implemented_by"]],
                "code_refs": f.get("code_refs", []),
                "couplings": f.get("couplings", []),
                "history": _history_for_entity(history, field="features", entity_id=entity_id),
                "tests": f["verified_by"], "evidence": f["evidence"]}
    if entity_id in contracts:
        c = contracts[entity_id]
        return {"contract": c, "owner": domains[c["owner_domain"]],
                "direct_contract_dependencies": [contract_ref(cid) for cid in c["depends_on"]],
                "history": _history_for_entity(history, field="contracts", entity_id=entity_id)}
    if entity_id in domains:
        return {"owner": domains[entity_id],
                "owned_contracts": [contract_ref(c["id"]) for c in contracts.values() if c["owner_domain"] == entity_id],
                "features": [feature_ref(f["id"]) for f in features.values() if f["domain"] == entity_id],
                "history": _history_for_entity(history, field="domains", entity_id=entity_id)}
    if entity_id in components:
        c = components[entity_id]
        return {"component": c, "owner": domains[c["owner_domain"]],
                "features": [feature_ref(f["id"]) for f in features.values() if entity_id in f["implemented_by"]],
                "history": _history_for_entity(history, field="components", entity_id=entity_id)}
    if entity_id in history_by_id:
        h = history_by_id[entity_id]
        return {
            "history_entry": h,
            "domains": [domains[did] for did in h["domains"]],
            "features": [feature_ref(fid) for fid in h["features"]],
            "contracts": [contract_ref(cid) for cid in _history_targets(h, "contracts")],
            "components": [components[cid] for cid in h["components"]],
        }
    raise ValueError(f"unknown catalog entity {entity_id!r}")


def query_impact(catalog: dict, entity_id: str) -> dict:
    """Show direct registered consumers; inspect actual behavior before propagating."""
    context = query_context(catalog, entity_id)
    features = catalog["features"]
    contracts = catalog["contracts"]
    if "history_entry" in context:
        h = context["history_entry"]
        targeted_contracts = set(_history_targets(h, "contracts"))
        return {
            "entity": entity_id,
            "direct_contract_consumers": [
                {k: c[k] for k in ("id", "name", "path", "owner_domain", "status")}
                for c in contracts if c["id"] in targeted_contracts
            ],
            "direct_feature_consumers": [
                {k: f[k] for k in ("id", "title", "domain", "spec_path", "status")}
                for f in features if f["id"] in h["features"]
            ],
            "recent_history": [h],
            "scope": "Registered direct history targets; inspect actual changed paths and contracts.",
        }
    if "contract" in context:
        consumers = [c for c in contracts if entity_id in c["depends_on"]]
        affected = [f for f in features if entity_id in f["contracts"]]
    elif "feature" in context:
        consumers = []
        affected = [f for f in features if entity_id in f["relations"]["depends_on"]]
    elif "component" in context:
        consumers = []
        affected = [f for f in features if entity_id in f["implemented_by"]]
    else:
        consumers = [c for c in contracts if c["owner_domain"] != entity_id and any(
            dep in {owned["id"] for owned in context["owned_contracts"]} for dep in c["depends_on"])]
        owned = {c["id"] for c in context["owned_contracts"]}
        affected = [f for f in features if f["domain"] != entity_id and owned.intersection(f["contracts"])]
    return {"entity": entity_id,
            "direct_contract_consumers": [{k: c[k] for k in ("id", "name", "path", "owner_domain", "status")} for c in consumers],
            "direct_feature_consumers": [{k: f[k] for k in ("id", "title", "domain", "spec_path", "status")} for f in affected],
            "recent_history": context.get("history", [])[:10],
            "scope": "Registered direct edges only; candidates, not mandatory edits. Check actual consumers and propagate only if their contract changes."}


def query_trace(catalog: dict, repo_root: Path, query: str) -> dict:
    """Bidirectional full-chain lookup: Name/Concept/Alias <-> Feature <-> Contract/Coupling <-> Component <-> Code Symbol <-> Tests <-> PR/Commit History."""
    needle = query.strip().lower()
    if not needle:
        raise ValueError("trace query must not be empty")
    raw_path = query.strip().lstrip("./").rstrip("/")
    norm_lower = raw_path.lower()
    raw_query_path = (repo_root / raw_path) if (raw_path and not Path(raw_path).is_absolute()) else None
    policy_path = repo_root / ARCH_POLICY_REL
    arch = validate_architecture_policy(repo_root, catalog) if policy_path.is_file() else None

    domains = {d["id"]: d for d in catalog["domains"]}
    components = {c["id"]: c for c in catalog["components"]}
    contracts = {c["id"]: c for c in catalog["contracts"]}
    features = {f["id"]: f for f in catalog["features"]}
    concepts = {c["id"]: c for c in catalog.get("concepts", [])}
    history = catalog.get("history", [])
    history_by_id = {h["id"]: h for h in history}

    matched_con_ids: set[str] = set()
    matched_dom_ids: set[str] = set()
    matched_cmp_ids: set[str] = set()
    matched_ctr_ids: set[str] = set()
    matched_ftr_ids: set[str] = set()
    matched_hist_ids: set[str] = set()
    matched_entities: list[dict] = []

    def _matches(fields: list[tuple[str, list[str] | str | None]]) -> list[str]:
        hits: list[str] = []
        for label, val in fields:
            if val is None:
                continue
            vals = val if isinstance(val, list) else [val]
            if any(needle in str(item).lower() for item in vals):
                hits.append(label)
        return hits

    for h in history:
        hits = _matches([
            ("id", h["id"]),
            ("pr_number", f"#{h['pr_number']}" if "pr_number" in h else None),
            ("commit", h["commit"]),
            ("title", h["title"]),
            ("url", h["url"]),
            ("paths", h["paths"]),
            ("historical_ids", [
                code for field, mapping in _HISTORY_SUCCESSORS.items()
                for code in h[field] if code in mapping
            ]),
        ])
        if hits:
            matched_hist_ids.add(h["id"])
            matched_entities.append({"id": h["id"], "kind": h["kind"], "label": h["title"], "matched_fields": hits})

    for con in concepts.values():
        hits = _matches([
            ("id", con["id"]),
            ("name", con["name"]),
            ("aliases", con["aliases"]),
            ("match_terms", con.get("match_terms", [])),
            ("summary", con["summary"]),
            ("canonical_doc", con["canonical_doc"]),
            ("code_refs", con["code_refs"]),
            ("verified_by", con["verified_by"]),
        ])
        if hits:
            matched_con_ids.add(con["id"])
            matched_entities.append({"id": con["id"], "kind": "concept", "label": con["name"], "matched_fields": hits})

    for dom in domains.values():
        hits = _matches([
            ("id", dom["id"]),
            ("name", dom["name"]),
            ("slug", dom["slug"]),
            ("aliases", dom.get("aliases", [])),
            ("doc_path", dom["doc_path"]),
            ("summary", dom["summary"]),
            ("capabilities", dom["capabilities"]),
        ])
        if hits:
            matched_dom_ids.add(dom["id"])
            matched_entities.append({"id": dom["id"], "kind": "domain", "label": dom["name"], "matched_fields": hits})

    for cmp_obj in components.values():
        hits = _matches([
            ("id", cmp_obj["id"]),
            ("name", cmp_obj["name"]),
            ("aliases", cmp_obj.get("aliases", [])),
            ("source_paths", cmp_obj["source_paths"]),
            ("code_refs", cmp_obj.get("code_refs", [])),
            ("summary", cmp_obj["summary"]),
        ])
        if hits:
            matched_cmp_ids.add(cmp_obj["id"])
            matched_entities.append({"id": cmp_obj["id"], "kind": "component", "label": cmp_obj["name"], "matched_fields": hits})

    for ctr in contracts.values():
        hits = _matches([
            ("id", ctr["id"]),
            ("name", ctr["name"]),
            ("aliases", ctr.get("aliases", [])),
            ("path", ctr["path"]),
            ("code_refs", ctr.get("code_refs", [])),
            ("summary", ctr["summary"]),
        ])
        if hits:
            matched_ctr_ids.add(ctr["id"])
            matched_entities.append({"id": ctr["id"], "kind": "contract", "label": ctr["name"], "matched_fields": hits})

    for ftr in features.values():
        hits = _matches([
            ("id", ftr["id"]),
            ("title", ftr["title"]),
            ("aliases", ftr.get("aliases", [])),
            ("capability", ftr["capability"]),
            ("spec_path", ftr["spec_path"]),
            ("code_refs", ftr.get("code_refs", [])),
            ("verified_by", ftr["verified_by"]),
            ("summary", ftr["summary"]),
        ])
        if hits:
            matched_ftr_ids.add(ftr["id"])
            matched_entities.append({"id": ftr["id"], "kind": "feature", "label": ftr["title"], "matched_fields": hits})

    # Reverse-lookup arbitrary source file / module paths by longest unit / source_paths prefix
    # and declared unit specs/contracts/concepts + file Spec: citations.
    matched_unit_specs: set[str] = set()
    if arch is not None and norm_lower:
        unit_hits = [
            u for u in arch["units"]
            if norm_lower == u["dir"].lower() or norm_lower.startswith(u["dir"].lower() + "/")
        ]
        if unit_hits:
            max_len = max(len(u["dir"]) for u in unit_hits)
            top_units = [u for u in unit_hits if len(u["dir"]) == max_len]
            if norm_lower.endswith((".rs", "/cargo.toml")):
                typed = [u for u in top_units if u["kind"] == "rust"]
                if typed:
                    top_units = typed
            elif norm_lower.endswith((*architecture_check.JS_SUFFIXES, "/package.json")):
                typed = [u for u in top_units if u["kind"] == "npm"]
                if typed:
                    top_units = typed
            for u in top_units:
                cmp_id = u["component"]
                if cmp_id not in matched_cmp_ids:
                    matched_cmp_ids.add(cmp_id)
                    matched_entities.append({
                        "id": cmp_id,
                        "kind": "component",
                        "label": components[cmp_id]["name"],
                        "matched_fields": ["unit_path_prefix"],
                    })
                matched_unit_specs.update(u.get("specs", []))
                for cid in u.get("contracts", []):
                    if cid in contracts and cid not in matched_ctr_ids:
                        matched_ctr_ids.add(cid)
                        matched_entities.append({
                            "id": cid,
                            "kind": "contract",
                            "label": contracts[cid]["name"],
                            "matched_fields": ["unit_manifest"],
                        })
                for con_id in u.get("concepts", []):
                    if con_id in concepts and con_id not in matched_con_ids:
                        matched_con_ids.add(con_id)
                        matched_entities.append({
                            "id": con_id,
                            "kind": "concept",
                            "label": concepts[con_id]["name"],
                            "matched_fields": ["unit_manifest"],
                        })

    if "/" in norm_lower:
        sp_hits: list[tuple[int, str]] = []
        for cmp_obj in components.values():
            for sp in cmp_obj.get("source_paths", []):
                sp_l = sp.rstrip("/").lower()
                if norm_lower == sp_l or norm_lower.startswith(sp_l + "/"):
                    sp_hits.append((len(sp_l), cmp_obj["id"]))
        if sp_hits:
            max_sp = max(length for length, _ in sp_hits)
            for length, cmp_id in sp_hits:
                if length == max_sp and cmp_id not in matched_cmp_ids:
                    matched_cmp_ids.add(cmp_id)
                    matched_entities.append({
                        "id": cmp_id,
                        "kind": "component",
                        "label": components[cmp_id]["name"],
                        "matched_fields": ["source_path_prefix"],
                    })

    if raw_query_path is not None and raw_query_path.is_file() and raw_query_path.suffix.lower() in CODE_SYMBOL_SUFFIXES:
        cited_docs, cited_ids = _extract_spec_citations_from_code(raw_query_path.read_text(encoding="utf-8"))
        matched_unit_specs.update(cited_docs)
        for ref_id in cited_ids:
            if ref_id in concepts and ref_id not in matched_con_ids:
                matched_con_ids.add(ref_id)
                matched_entities.append({
                    "id": ref_id,
                    "kind": "concept",
                    "label": concepts[ref_id]["name"],
                    "matched_fields": ["code_spec_comment"],
                })
            elif ref_id in contracts and ref_id not in matched_ctr_ids:
                matched_ctr_ids.add(ref_id)
                matched_entities.append({
                    "id": ref_id,
                    "kind": "contract",
                    "label": contracts[ref_id]["name"],
                    "matched_fields": ["code_spec_comment"],
                })
            elif ref_id in features and ref_id not in matched_ftr_ids:
                matched_ftr_ids.add(ref_id)
                matched_entities.append({
                    "id": ref_id,
                    "kind": "feature",
                    "label": features[ref_id]["title"],
                    "matched_fields": ["code_spec_comment"],
                })

    for spec_doc in sorted(matched_unit_specs):
        for con in concepts.values():
            if _strip_anchor(con["canonical_doc"]) == spec_doc and con["id"] not in matched_con_ids:
                matched_con_ids.add(con["id"])
                matched_entities.append({
                    "id": con["id"],
                    "kind": "concept",
                    "label": con["name"],
                    "matched_fields": ["unit_spec_doc"],
                })
        for ctr in contracts.values():
            if ctr["path"] == spec_doc and ctr["id"] not in matched_ctr_ids:
                matched_ctr_ids.add(ctr["id"])
                matched_entities.append({
                    "id": ctr["id"],
                    "kind": "contract",
                    "label": ctr["name"],
                    "matched_fields": ["unit_spec_doc"],
                })
        for ftr in features.values():
            if ftr.get("spec_path") == spec_doc and ftr["id"] not in matched_ftr_ids:
                matched_ftr_ids.add(ftr["id"])
                matched_entities.append({
                    "id": ftr["id"],
                    "kind": "feature",
                    "label": ftr["title"],
                    "matched_fields": ["unit_spec_doc"],
                })

    if not matched_entities:
        raise ValueError(f"no catalog entity, concept, alias, path, code symbol, or PR/commit matches {query!r}")

    # Expand bidirectional chain
    expanded_con_ids = set(matched_con_ids)
    expanded_ftr_ids = set(matched_ftr_ids)
    expanded_ctr_ids = set(matched_ctr_ids)
    expanded_cmp_ids = set(matched_cmp_ids)
    expanded_dom_ids = set(matched_dom_ids)
    expanded_hist_ids = set(matched_hist_ids)

    for hid in matched_hist_ids:
        h = history_by_id[hid]
        expanded_dom_ids.update(h["domains"])
        expanded_con_ids.update(_history_targets(h, "concepts"))
        expanded_ftr_ids.update(h["features"])
        expanded_ctr_ids.update(_history_targets(h, "contracts"))
        expanded_cmp_ids.update(h["components"])

    for con_id in list(expanded_con_ids):
        con = concepts[con_id]
        expanded_dom_ids.add(con["domain"])
        expanded_ftr_ids.update(con["features"])
        expanded_ctr_ids.update(con["contracts"])
        expanded_cmp_ids.update(con["components"])

    for ftr in features.values():
        if ftr["domain"] in matched_dom_ids:
            expanded_ftr_ids.add(ftr["id"])
        if any(cid in matched_cmp_ids for cid in ftr["implemented_by"]):
            expanded_ftr_ids.add(ftr["id"])
        if any(ctrid in matched_ctr_ids for ctrid in ftr["contracts"]):
            expanded_ftr_ids.add(ftr["id"])

    for fid in expanded_ftr_ids:
        f = features[fid]
        expanded_dom_ids.add(f["domain"])
        expanded_ctr_ids.update(f["contracts"])
        expanded_cmp_ids.update(f["implemented_by"])
    for cid in list(expanded_ctr_ids):
        c = contracts[cid]
        expanded_dom_ids.add(c["owner_domain"])
        expanded_ctr_ids.update(c["depends_on"])
    for cid in expanded_cmp_ids:
        expanded_dom_ids.add(components[cid]["owner_domain"])

    # Reverse-link related concepts and PR/commit history from expanded entities
    for con in concepts.values():
        if (
            any(fid in expanded_ftr_ids for fid in con["features"])
            or any(cid in expanded_cmp_ids for cid in con["components"])
            or any(ctrid in expanded_ctr_ids for ctrid in con["contracts"])
        ):
            expanded_con_ids.add(con["id"])

    for h in history:
        if (
            any(cid in expanded_con_ids for cid in _history_targets(h, "concepts"))
            or any(fid in expanded_ftr_ids for fid in h["features"])
            or any(cid in expanded_cmp_ids for cid in h["components"])
            or any(ctrid in expanded_ctr_ids for ctrid in _history_targets(h, "contracts"))
        ):
            expanded_hist_ids.add(h["id"])

    names_and_aliases: list[str] = []
    couplings: list[str] = []
    code_refs: list[str] = []
    verified_by: list[str] = []

    def _extend_unique(dst: list[str], items: list[str]) -> None:
        seen = set(dst)
        for item in items:
            if item not in seen:
                seen.add(item)
                dst.append(item)

    for con_id in sorted(expanded_con_ids):
        con = concepts[con_id]
        _extend_unique(names_and_aliases, [con["name"], *con["aliases"]])
        _extend_unique(couplings, con.get("couplings", []))
        _extend_unique(code_refs, con["code_refs"])
        _extend_unique(verified_by, con["verified_by"])
    for did in sorted(expanded_dom_ids):
        d = domains[did]
        _extend_unique(names_and_aliases, [d["name"], *d.get("aliases", [])])
        _extend_unique(couplings, d.get("couplings", []))
    for cid in sorted(expanded_ctr_ids):
        c = contracts[cid]
        _extend_unique(names_and_aliases, [c["name"], *c.get("aliases", [])])
        _extend_unique(couplings, c.get("couplings", []))
        _extend_unique(code_refs, c.get("code_refs", []))
    for fid in sorted(expanded_ftr_ids):
        f = features[fid]
        _extend_unique(names_and_aliases, [f["title"], *f.get("aliases", [])])
        _extend_unique(couplings, f.get("couplings", []))
        _extend_unique(code_refs, f.get("code_refs", []))
        _extend_unique(verified_by, f["verified_by"])
    for cid in sorted(expanded_cmp_ids):
        c = components[cid]
        _extend_unique(names_and_aliases, [c["name"], *c.get("aliases", [])])
        _extend_unique(code_refs, c.get("code_refs", []))

    arch_units_out: list[dict] = []
    if arch is not None:
        rev_deps: dict[str, list[str]] = {u["name"]: [] for u in arch["units"]}
        for u in arch["units"]:
            for dep in u.get("internal_normal_deps", []):
                if dep in rev_deps:
                    rev_deps[dep].append(u["name"])
        for u in arch["units"]:
            if (
                u.get("component") in expanded_cmp_ids
                or needle in u["dir"].lower()
                or needle in u["name"].lower()
                or norm_lower == u["dir"].lower()
                or norm_lower.startswith(u["dir"].lower() + "/")
            ):
                arch_units_out.append({
                    "name": u["name"],
                    "kind": u["kind"],
                    "layer": u["layer"],
                    "dir": u["dir"],
                    "component": u.get("component"),
                    "specs": u.get("specs", []),
                    "contracts": u.get("contracts", []),
                    "concepts": u.get("concepts", []),
                    "internal_normal_deps": sorted(u.get("internal_normal_deps", [])),
                    "reverse_dependents": sorted(rev_deps.get(u["name"], [])),
                })

    history_out = [
        {
            "id": h["id"],
            "kind": h["kind"],
            **({"pr_number": h["pr_number"]} if "pr_number" in h else {}),
            "commit": h["commit"],
            "title": h["title"],
            **({"merged_at": h["merged_at"]} if "merged_at" in h else {}),
            "url": h["url"],
            "paths": h["paths"],
        }
        for h in sorted(
            (item for item in history if item["id"] in expanded_hist_ids),
            key=lambda item: (0 if item["id"] in matched_hist_ids else 1),
        )
    ]

    return {
        "query": query,
        "matched_entities": matched_entities,
        "names_and_aliases": names_and_aliases,
        "concepts": [
            {
                "id": concepts[cid]["id"],
                "name": concepts[cid]["name"],
                "aliases": concepts[cid]["aliases"],
                "canonical_doc": concepts[cid]["canonical_doc"],
                "features": concepts[cid]["features"],
                "contracts": concepts[cid]["contracts"],
                "components": concepts[cid]["components"],
                "code_refs": concepts[cid]["code_refs"],
                "verified_by": concepts[cid]["verified_by"],
            }
            for cid in sorted(expanded_con_ids)
        ],
        "domains": [{k: domains[did][k] for k in ("id", "name", "doc_path")} for did in sorted(expanded_dom_ids)],
        "features": [
            {
                "id": features[fid]["id"],
                "title": features[fid]["title"],
                "status": features[fid]["status"],
                "spec_path": features[fid]["spec_path"],
                "contracts": features[fid]["contracts"],
                "implemented_by": features[fid]["implemented_by"],
                "relations": features[fid]["relations"],
                "code_refs": features[fid].get("code_refs", []),
            }
            for fid in sorted(expanded_ftr_ids)
        ],
        "contracts": [
            {
                "id": contracts[cid]["id"],
                "name": contracts[cid]["name"],
                "status": contracts[cid]["status"],
                "path": contracts[cid]["path"],
                "depends_on": contracts[cid]["depends_on"],
                "code_refs": contracts[cid].get("code_refs", []),
            }
            for cid in sorted(expanded_ctr_ids)
        ],
        "components": [
            {
                "id": components[cid]["id"],
                "name": components[cid]["name"],
                "kind": components[cid]["kind"],
                "status": components[cid]["status"],
                "source_paths": components[cid]["source_paths"],
                "code_refs": components[cid].get("code_refs", []),
            }
            for cid in sorted(expanded_cmp_ids)
        ],
        "couplings": couplings,
        "code_refs": code_refs,
        "verified_by": verified_by,
        "history": history_out,
        "architecture_units": arch_units_out,
    }


# Architecture policy, dependency graph and Mermaid checks live in the helper
# module so docs_catalog.py stays the single CLI/CI entry point.
ARCH_BEGIN_MARKER = architecture_check.ARCH_BEGIN_MARKER
ARCH_END_MARKER = architecture_check.ARCH_END_MARKER
validate_architecture_policy = architecture_check.validate_architecture_policy
render_architecture_model_block = architecture_check.render_architecture_model_block
replace_generated_arch_block = architecture_check.replace_generated_arch_block
check_mermaid_blocks = architecture_check.check_mermaid_blocks
TARGET_PROFILES = architecture_check.TARGET_PROFILES


SKIP_DIRS = {
    ".git", ".gpui-mobile", ".ibex-source", ".zed-source", ".cavetto",
    "node_modules", "target", "vendor", "dist", ".venv",
}


def collect_repo_markdown_files(repo_root: Path) -> list[Path]:
    files: list[Path] = []
    for directory, dirs, names in os.walk(repo_root):
        parent = Path(directory)
        if not parent.is_relative_to(repo_root / "docs"):
            dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
        files.extend(parent / name for name in names if name.endswith(".md"))
    return sorted(files)


def check_document_ownership(repo_root: Path, catalog: dict, markdown_files: list[Path]) -> None:
    """Check reverse ownership as well as the catalog's forward file references."""
    index_path = repo_root / "docs/README.md"
    if not index_path.is_file():
        raise ValueError("missing document index docs/README.md")
    index = index_path.read_text(encoding="utf-8")
    indexed = {
        Path("docs") / _strip_anchor(target).split("?", 1)[0]
        for line in index.splitlines()
        for target in _markdown_link_targets(line)
        if not _is_external_markdown_target(target)
    }
    indexed_dirs = {p.parts[:2] for p in indexed}
    domains = {d["doc_path"] for d in catalog["domains"]}
    features = {f["spec_path"] for f in catalog["features"] if f["spec_path"]}
    code_dirs = {"apps", "crates", "packages", "platforms", "renderers", "schemas", "shared", "tests", "tools"}
    for path in markdown_files:
        rel = path.relative_to(repo_root)
        name = rel.as_posix()
        if rel.parent == Path(".") and name not in {"AGENTS.md", "README.md"}:
            raise ValueError(f"{name}: standalone root document, see docs/README.md for ownership")
        if rel.parts[0] in code_dirs and rel.name != "README.md":
            raise ValueError(f"{name}: update the module README or owning document in docs/README.md")
        if name.startswith("docs/product/domains/") and name not in domains:
            raise ValueError(f"{name}: missing domain doc_path in docs/product/catalog.json")
        if name.startswith("docs/product/features/") and name not in features:
            raise ValueError(f"{name}: missing feature spec_path in docs/product/catalog.json")
        if name == "docs/README.md" or not name.startswith("docs/"):
            continue
        if rel.parent in {Path("docs"), Path("docs/product")} or name.startswith("docs/specs/"):
            if rel not in indexed:
                raise ValueError(f"{name}: missing direct link in docs/README.md")
        elif rel.parts[:2] not in indexed_dirs:
            raise ValueError(f"{name}: unknown document directory, see docs/README.md")


def _display_path(path: Path, repo_root: Path) -> str:
    try:
        return path.resolve().relative_to(repo_root).as_posix()
    except ValueError:
        return str(path)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo-root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--catalog", type=Path, default=Path("docs/product/catalog.json"))
    parser.add_argument("--output", type=Path, default=Path("docs/product/feature-catalog.md"))
    parser.add_argument("--generate", action="store_true", help="Regenerate feature-catalog.md and ARCHITECTURE_MAP inventory")
    parser.add_argument("--check", action="store_true", help="Validate catalog, architecture policy, links, and generated freshness")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--context", metavar="ID", help="Show bounded context for a catalog entity")
    group.add_argument("--impact", metavar="ID", help="Show direct registered consumers")
    group.add_argument("--trace", metavar="QUERY", help="Trace full chain by name, alias, ID, file path, or code symbol")
    group.add_argument("--queue", action="store_true", help="Show outstanding delivery work, with ready items first")
    args = parser.parse_args(argv)

    if not args.generate and not args.check and not args.context and not args.impact and not args.trace and not args.queue:
        args.check = True

    repo_root = args.repo_root.resolve()
    catalog_path = (repo_root / args.catalog) if not args.catalog.is_absolute() else args.catalog
    output_path = (repo_root / args.output) if not args.output.is_absolute() else args.output
    default_output = (repo_root / "docs/product/feature-catalog.md").resolve()

    catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
    verified: _VerifiedSymbols = set()
    validate_catalog(catalog, repo_root, verified=verified)
    if args.context or args.impact or args.trace or args.queue:
        if args.generate or args.check:
            parser.error("query options cannot be combined with --generate or --check")
        if args.queue:
            result = delivery_queue(catalog, repo_root)
        elif args.context:
            result = query_context(catalog, args.context)
        elif args.impact:
            result = query_impact(catalog, args.impact)
        else:
            result = query_trace(catalog, repo_root, args.trace)
        print(json.dumps(result, indent=2, ensure_ascii=False))
        return 0
    rendered = render_feature_catalog_markdown(catalog)

    if args.generate:
        output_path.parent.mkdir(parents=True, exist_ok=True)
        output_path.write_text(rendered, encoding="utf-8")
        print(f"Generated {_display_path(output_path, repo_root)} ({len(catalog['features'])} features)")
        arch = validate_architecture_policy(repo_root, catalog, enforce_rust_boundaries=True)
        arch_map_path = repo_root / ARCH_MAP_REL
        if output_path.resolve() == default_output and arch_map_path.is_file():
            updated_map = replace_generated_arch_block(
                arch_map_path.read_text(encoding="utf-8"),
                render_architecture_model_block(arch, catalog),
            )
            arch_map_path.write_text(updated_map, encoding="utf-8")
            print(f"Updated {ARCH_MAP_REL.as_posix()} ({len(arch['units'])} units)")

    if args.check:
        if not output_path.is_file():
            raise SystemExit(f"ERROR: missing generated catalog file {_display_path(output_path, repo_root)}; run --generate")
        current = output_path.read_text(encoding="utf-8")
        if current != rendered:
            raise SystemExit(
                f"ERROR: {_display_path(output_path, repo_root)} is out of sync with {_display_path(catalog_path, repo_root)}; run --generate"
            )
        arch = validate_architecture_policy(repo_root, catalog, enforce_rust_boundaries=True)
        arch_map_path = repo_root / ARCH_MAP_REL
        if not arch_map_path.is_file():
            raise SystemExit(f"ERROR: missing architecture map {ARCH_MAP_REL.as_posix()}")
        expected_map = replace_generated_arch_block(
            arch_map_path.read_text(encoding="utf-8"),
            render_architecture_model_block(arch, catalog),
        )
        if arch_map_path.read_text(encoding="utf-8") != expected_map:
            raise SystemExit(
                f"ERROR: {ARCH_MAP_REL.as_posix()} generated inventory is out of sync; run --generate"
            )
        if catalog.get("concepts"):
            ref_files = {
                _strip_anchor(r)
                for sec in ("concepts", "contracts", "components", "features")
                for item in catalog.get(sec, [])
                for r in item.get("code_refs", []) + item.get("verified_by", [])
            }
            uncovered_units = [
                f"{u['name']} ({u['dir']})"
                for u in arch["units"]
                if not any(rf == u["dir"] or rf.startswith(u["dir"] + "/") for rf in ref_files)
            ]
            if uncovered_units:
                raise SystemExit(
                    f"ERROR: architecture units missing from catalog code_refs/verified_by: {uncovered_units}"
                )
        markdown_files = collect_repo_markdown_files(repo_root)
        check_document_ownership(repo_root, catalog, markdown_files)
        check_markdown_links(repo_root, markdown_files, verified=verified)
        cited_docs = check_inline_concept_citations(repo_root, catalog, markdown_files)
        cited_code_entries = check_code_doc_citations(repo_root, catalog, arch)
        mermaid_blocks = check_mermaid_blocks(repo_root, markdown_files)
        print(
            f"OK: validated {len(catalog['domains'])} domains, {len(catalog['components'])} components, "
            f"{len(catalog['contracts'])} contracts, {len(catalog['features'])} features, "
            f"{len(catalog.get('concepts', []))} concepts ({cited_docs} cited active docs, "
            f"{cited_code_entries} cited unit entries), "
            f"{len(arch['units'])} architecture units, {mermaid_blocks} Mermaid blocks, and markdown links."
        )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except ValueError as err:
        print(f"VALIDATION ERROR: {err}", file=sys.stderr)
        raise SystemExit(1)
