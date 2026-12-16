#!/usr/bin/env python3
"""Validate docs/product/catalog.json and generate read-only docs/product/feature-catalog.md."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import tomllib
from pathlib import Path

ARCH_POLICY_REL = Path("docs/architecture-policy.json")
ARCH_MAP_REL = Path("docs/ARCHITECTURE_MAP.zh-CN.md")
ARCH_BEGIN_MARKER = "<!-- BEGIN GENERATED: ARCH_MODEL -->"
ARCH_END_MARKER = "<!-- END GENERATED: ARCH_MODEL -->"

DOM_ID_RE = re.compile(r"^DOM-[A-Z]{3}$")
CMP_ID_RE = re.compile(r"^CMP-[A-Z0-9-]+$")
CTR_ID_RE = re.compile(r"^CTR-[A-Z0-9.-]+$")
FTR_ID_RE = re.compile(r"^FTR-[A-Z]{3}-\d{3}$")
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


def _check_exact_keys(obj: dict, expected: set[str], ctx: str) -> None:
    missing = sorted(expected - set(obj.keys()))
    extra = sorted(set(obj.keys()) - expected)
    if missing:
        raise ValueError(f"{ctx}: missing required keys {missing}")
    if extra:
        raise ValueError(f"{ctx}: unexpected keys {extra}")


def _strip_anchor(path_str: str) -> str:
    return path_str.split("#", 1)[0].split("::", 1)[0]


def validate_catalog(catalog: dict, repo_root: Path) -> None:
    if not isinstance(catalog, dict):
        raise ValueError("catalog root must be a JSON object")

    _check_exact_keys(
        catalog,
        {"schema", "version", "domains", "components", "contracts", "features"},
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
        _check_exact_keys(dom, {"id", "slug", "name", "summary", "doc_path", "capabilities"}, ctx)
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
        _check_exact_keys(
            cmp_obj,
            {"id", "name", "kind", "status", "owner_domain", "source_paths", "summary"},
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
        _check_exact_keys(ctr, {"id", "name", "kind", "status", "path", "version", "summary", "owner_domain", "depends_on"}, ctx)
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
        _check_exact_keys(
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
            vb_path = repo_root / _strip_anchor(vb)
            if not vb_path.exists():
                raise ValueError(f"{ctx} ({ftr_id}): missing verified_by target '{vb}'")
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


def check_markdown_links(repo_root: Path, markdown_files: list[Path]) -> None:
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
            for match in MD_LINK_RE.finditer(line):
                target = match.group(1).strip()
                if (
                    not target
                    or target.startswith("#")
                    or target.startswith("http://")
                    or target.startswith("https://")
                    or target.startswith("mailto:")
                ):
                    continue
                target_path = _strip_anchor(target)
                if not target_path:
                    continue
                resolved = (md_file.parent / target_path).resolve()
                try:
                    resolved.relative_to(repo_root.resolve())
                except ValueError as exc:
                    raise ValueError(
                        f"{md_file.relative_to(repo_root)}:{line_no}: link escapes repo root: {target}"
                    ) from exc
                if not resolved.exists():
                    raise ValueError(
                        f"{md_file.relative_to(repo_root)}:{line_no}: broken link target '{target}'"
                    )


def render_feature_catalog_markdown(catalog: dict) -> str:
    domains = catalog["domains"]
    components = {c["id"]: c for c in catalog["components"]}
    contracts = {c["id"]: c for c in catalog["contracts"]}
    features = catalog["features"]

    dev_counts = {k: 0 for k in ("implemented", "in_progress", "not_started", "blocked")}
    ver_counts = {k: 0 for k in ("verified", "partial", "not_verified", "regressed")}
    for f in features:
        dev_counts[f["status"]["development"]] += 1
        ver_counts[f["status"]["verification"]] += 1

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
        "",
        "## Domains & Features",
        "",
    ]

    features_by_domain: dict[str, list[dict]] = {d["id"]: [] for d in domains}
    for f in features:
        features_by_domain[f["domain"]].append(f)

    for dom in domains:
        dom_doc_rel = Path(dom["doc_path"]).relative_to("docs/product").as_posix()
        lines.append(f"### {dom['id']} — [{dom['name']}]({dom_doc_rel})")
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
            deps = ", ".join(f"`{d}`" for d in f["relations"]["depends_on"]) or "—"
            impls = ", ".join(f"`{c}`" for c in f["implemented_by"]) or "—"
            lines.append(
                f"| `{f['id']}` | {f['title']} | {f['capability']} | `{st['decision']}` | `{st['development']}` | `{st['verification']}` | {spec_cell} | {deps} | {impls} |"
            )
        lines.append("")

    lines.extend([
        "## Components",
        "",
        "| Component ID | Name | Kind | Status | Owner | Source Paths |",
        "|---|---|---|---|---|---|",
    ])
    for cmp_obj in catalog["components"]:
        paths = ", ".join(f"`{p}`" for p in cmp_obj["source_paths"]) or "—"
        lines.append(
            f"| `{cmp_obj['id']}` | {cmp_obj['name']} | `{cmp_obj['kind']}` | `{cmp_obj['status']}` | `{cmp_obj['owner_domain']}` | {paths} |"
        )

    lines.extend([
        "",
        "## Contracts & Schemas",
        "",
        "| Contract ID | Name | Kind | Status | Version | Owner | Direct dependencies | Path |",
        "|---|---|---|---|---|---|---|---|",
    ])
    for ctr in catalog["contracts"]:
        ctr_rel = Path(ctr["path"]).as_posix()
        deps = ", ".join(f"`{dep}`" for dep in ctr["depends_on"]) or "—"
        lines.append(
            f"| `{ctr['id']}` | {ctr['name']} | `{ctr['kind']}` | `{ctr['status']}` | `{ctr['version']}` | `{ctr['owner_domain']}` | {deps} | `{ctr_rel}` |"
        )
    lines.append("")
    return "\n".join(lines)


def query_context(catalog: dict, entity_id: str) -> dict:
    """Return bounded navigation, not a mandatory reading list."""
    domains = {d["id"]: d for d in catalog["domains"]}
    features = {f["id"]: f for f in catalog["features"]}
    contracts = {c["id"]: c for c in catalog["contracts"]}
    components = {c["id"]: c for c in catalog["components"]}
    def contract_ref(cid):
        c = contracts[cid]
        return {k: c[k] for k in ("id", "name", "path", "status", "owner_domain")}
    def feature_ref(fid):
        f = features[fid]
        return {k: f[k] for k in ("id", "title", "domain", "spec_path", "status")}
    if entity_id in features:
        f = features[entity_id]
        return {"feature": feature_ref(entity_id), "owner": domains[f["domain"]],
                "contracts": [contract_ref(cid) for cid in f["contracts"]],
                "direct_feature_dependencies": [feature_ref(fid) for fid in f["relations"]["depends_on"]],
                "components": [components[cid] for cid in f["implemented_by"]],
                "tests": f["verified_by"], "evidence": f["evidence"]}
    if entity_id in contracts:
        c = contracts[entity_id]
        return {"contract": c, "owner": domains[c["owner_domain"]],
                "direct_contract_dependencies": [contract_ref(cid) for cid in c["depends_on"]]}
    if entity_id in domains:
        return {"owner": domains[entity_id],
                "owned_contracts": [contract_ref(c["id"]) for c in contracts.values() if c["owner_domain"] == entity_id],
                "features": [feature_ref(f["id"]) for f in features.values() if f["domain"] == entity_id]}
    if entity_id in components:
        c = components[entity_id]
        return {"component": c, "owner": domains[c["owner_domain"]],
                "features": [feature_ref(f["id"]) for f in features.values() if entity_id in f["implemented_by"]]}
    raise ValueError(f"unknown catalog entity {entity_id!r}")


def query_impact(catalog: dict, entity_id: str) -> dict:
    """Show direct registered consumers; inspect actual behavior before propagating."""
    context = query_context(catalog, entity_id)
    features = catalog["features"]
    contracts = catalog["contracts"]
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
            "scope": "Registered direct edges only; candidates, not mandatory edits. Check actual consumers and propagate only if their contract changes."}


def _extract_cargo_deps(cargo_data: dict) -> dict[str, set[str]]:
    deps: dict[str, set[str]] = {"normal": set(), "dev": set()}

    def _collect(table: object, kind: str) -> None:
        if not isinstance(table, dict):
            return
        for key, spec in table.items():
            real_name = spec.get("package", key) if isinstance(spec, dict) else key
            deps[kind].add(real_name)

    _collect(cargo_data.get("dependencies"), "normal")
    _collect(cargo_data.get("dev-dependencies"), "dev")
    _collect(cargo_data.get("build-dependencies"), "dev")
    target_tbl = cargo_data.get("target")
    if isinstance(target_tbl, dict):
        for target_cfg in target_tbl.values():
            if isinstance(target_cfg, dict):
                _collect(target_cfg.get("dependencies"), "normal")
                _collect(target_cfg.get("dev-dependencies"), "dev")
                _collect(target_cfg.get("build-dependencies"), "dev")
    return deps


def validate_architecture_policy(repo_root: Path, catalog: dict) -> dict:
    policy_path = repo_root / ARCH_POLICY_REL
    if not policy_path.is_file():
        raise ValueError(f"missing architecture policy file: {ARCH_POLICY_REL.as_posix()}")
    policy = json.loads(policy_path.read_text(encoding="utf-8"))
    if policy.get("schema") != "cavetto-arch-policy/0.1":
        raise ValueError(f"unsupported architecture policy schema: {policy.get('schema')!r}")

    layers = policy.get("layers")
    if not isinstance(layers, dict) or not layers:
        raise ValueError("architecture policy must define non-empty 'layers'")

    domain_ids = {d["id"] for d in catalog["domains"]}
    component_ids = {c["id"] for c in catalog["components"]}

    units: list[dict] = []
    rust_units_by_pkg: dict[str, dict] = {}
    discovered_rust_dirs: set[str] = set()

    cargo_manifests = sorted(
        list((repo_root / "crates").glob("*/Cargo.toml"))
        + list((repo_root / "apps").glob("*/Cargo.toml"))
    )
    for manifest in cargo_manifests:
        rel_dir = manifest.parent.relative_to(repo_root).as_posix()
        discovered_rust_dirs.add(rel_dir)
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        pkg = data.get("package") or {}
        pkg_name = pkg.get("name")
        if not isinstance(pkg_name, str) or not pkg_name:
            raise ValueError(f"{rel_dir}/Cargo.toml: missing [package].name")
        meta = (pkg.get("metadata") or {}).get("cavetto")
        if not isinstance(meta, dict):
            raise ValueError(f"{rel_dir}/Cargo.toml: missing [package.metadata.cavetto]")
        _check_exact_keys(meta, {"layer", "owner_domain", "component", "role"}, f"{rel_dir}/Cargo.toml [package.metadata.cavetto]")
        layer = _require_non_empty_str(meta, "layer", rel_dir)
        if layer not in layers:
            raise ValueError(f"{rel_dir}/Cargo.toml: unknown layer {layer!r}")
        owner_domain = _require_non_empty_str(meta, "owner_domain", rel_dir)
        if owner_domain not in domain_ids:
            raise ValueError(f"{rel_dir}/Cargo.toml: unknown owner_domain {owner_domain!r}")
        component = _require_non_empty_str(meta, "component", rel_dir)
        if component not in component_ids:
            raise ValueError(f"{rel_dir}/Cargo.toml: unknown component {component!r}")
        role = _require_non_empty_str(meta, "role", rel_dir)

        deps = _extract_cargo_deps(data)
        unit = {
            "kind": "rust",
            "dir": rel_dir,
            "name": pkg_name,
            "layer": layer,
            "owner_domain": owner_domain,
            "component": component,
            "role": role,
            "deps": deps,
        }
        if pkg_name in rust_units_by_pkg:
            raise ValueError(f"duplicate Rust package name {pkg_name!r}")
        rust_units_by_pkg[pkg_name] = unit
        units.append(unit)

    root_cargo = repo_root / "Cargo.toml"
    if root_cargo.is_file():
        root_data = tomllib.loads(root_cargo.read_text(encoding="utf-8"))
        members = (root_data.get("workspace") or {}).get("members", [])
        for member in members:
            if member not in discovered_rust_dirs:
                raise ValueError(f"Cargo.toml workspace member {member!r} was not covered by architecture scan")

    for pkg_manifest in sorted((repo_root / "packages").glob("*/package.json")):
        rel_dir = pkg_manifest.parent.relative_to(repo_root).as_posix()
        data = json.loads(pkg_manifest.read_text(encoding="utf-8"))
        pkg_name = _require_non_empty_str(data, "name", rel_dir)
        meta = data.get("cavetto")
        if not isinstance(meta, dict):
            raise ValueError(f"{rel_dir}/package.json: missing 'cavetto' metadata object")
        _check_exact_keys(meta, {"layer", "owner_domain", "component", "role"}, f"{rel_dir}/package.json cavetto")
        layer = _require_non_empty_str(meta, "layer", rel_dir)
        if layer not in layers:
            raise ValueError(f"{rel_dir}/package.json: unknown layer {layer!r}")
        owner_domain = _require_non_empty_str(meta, "owner_domain", rel_dir)
        if owner_domain not in domain_ids:
            raise ValueError(f"{rel_dir}/package.json: unknown owner_domain {owner_domain!r}")
        component = _require_non_empty_str(meta, "component", rel_dir)
        if component not in component_ids:
            raise ValueError(f"{rel_dir}/package.json: unknown component {component!r}")
        role = _require_non_empty_str(meta, "role", rel_dir)
        units.append({
            "kind": "npm",
            "dir": rel_dir,
            "name": pkg_name,
            "layer": layer,
            "owner_domain": owner_domain,
            "component": component,
            "role": role,
            "deps": {"normal": set(), "dev": set()},
        })

    exceptions_raw = policy.get("known_violations", [])
    exceptions_by_key: dict[tuple[str, str, str], dict] = {}
    for idx, ex in enumerate(exceptions_raw):
        ctx = f"known_violations[{idx}]"
        _check_exact_keys(ex, {"id", "from", "kind", "target", "invariant", "verdict", "reason"}, ctx)
        key = (ex["from"], ex["kind"], ex["target"])
        if key in exceptions_by_key:
            raise ValueError(f"{ctx}: duplicate exception key {key}")
        exceptions_by_key[key] = ex

    used_exception_keys: set[tuple[str, str, str]] = set()
    unit_exceptions: dict[str, list[dict]] = {}

    for unit in units:
        if unit["kind"] != "rust":
            continue
        layer_cfg = layers[unit["layer"]]
        allowed_layers = set(layer_cfg["allowed_internal_layers"])
        forbidden_ext = set(layer_cfg["forbidden_external_deps"])
        unit_internal_normal: list[str] = []

        for dep_kind in ("normal", "dev"):
            for target in sorted(unit["deps"][dep_kind]):
                if target in rust_units_by_pkg:
                    if dep_kind == "normal":
                        unit_internal_normal.append(target)
                    target_layer = rust_units_by_pkg[target]["layer"]
                    if target_layer not in allowed_layers:
                        ex_key = (unit["name"], f"internal_{dep_kind}", target)
                        if ex_key not in exceptions_by_key:
                            raise ValueError(
                                f"architecture dependency violation: {unit['name']} ({unit['layer']}) -> "
                                f"{target} ({target_layer}) [{dep_kind}] is not allowed by {ARCH_POLICY_REL.as_posix()}"
                            )
                        used_exception_keys.add(ex_key)
                        unit_exceptions.setdefault(unit["name"], []).append(exceptions_by_key[ex_key])
                elif target in forbidden_ext:
                    ex_key = (unit["name"], f"external_{dep_kind}", target)
                    if ex_key not in exceptions_by_key:
                        raise ValueError(
                            f"architecture external dependency violation: {unit['name']} ({unit['layer']}) -> "
                            f"{target} [{dep_kind}] is forbidden by {ARCH_POLICY_REL.as_posix()}"
                        )
                    used_exception_keys.add(ex_key)
                    unit_exceptions.setdefault(unit["name"], []).append(exceptions_by_key[ex_key])

        unit["internal_normal_deps"] = sorted(unit_internal_normal)

    stale_keys = sorted(set(exceptions_by_key.keys()) - used_exception_keys)
    if stale_keys:
        raise ValueError(f"stale known_violations in {ARCH_POLICY_REL.as_posix()}: {stale_keys}")

    exception = policy.get("gpui_exception")
    if not isinstance(exception, dict):
        raise ValueError("architecture policy must define 'gpui_exception'")
    for field in ("id", "scope", "upstream", "maintenance", "review_rule", "exit_criteria"):
        _require_non_empty_str(exception, field, "gpui_exception")
    manifest_rel = _require_non_empty_str(exception, "manifest", "gpui_exception")
    manifest_file = repo_root / manifest_rel
    if not manifest_file.is_file():
        raise ValueError(f"missing GPUI upstream manifest: {manifest_rel}")
    actual_sha = hashlib.sha256(manifest_file.read_bytes()).hexdigest()
    expected_sha = _require_non_empty_str(exception, "manifest_sha256", "gpui_exception")
    if actual_sha != expected_sha:
        raise ValueError(
            f"GPUI upstream manifest {manifest_rel} changed (sha256={actual_sha}, expected={expected_sha}); "
            "per I2/A13, update gpui_exception in architecture policy only through explicit architecture review"
        )
    allowed_scripts = sorted(_require_str_list(exception, "allowed_patch_scripts", "gpui_exception"))
    actual_scripts = sorted(p.relative_to(repo_root).as_posix() for p in (repo_root / "tools").glob("patch_zed_*.py"))
    if actual_scripts != allowed_scripts:
        raise ValueError(
            f"GPUI patch script set is frozen (actual={actual_scripts}, policy={allowed_scripts}); "
            "per I2/A13, update gpui_exception only through explicit architecture review"
        )
    script_hashes = exception.get("patch_script_sha256")
    if not isinstance(script_hashes, dict) or sorted(script_hashes) != allowed_scripts:
        raise ValueError("gpui_exception.patch_script_sha256 must cover exactly allowed_patch_scripts")
    for script in allowed_scripts:
        expected_script_sha = _require_non_empty_str(script_hashes, script, "gpui_exception.patch_script_sha256")
        script_path = repo_root / script
        if not script_path.is_file():
            raise ValueError(f"missing GPUI patch script: {script}")
        actual_script_sha = hashlib.sha256(script_path.read_bytes()).hexdigest()
        if actual_script_sha != expected_script_sha:
            raise ValueError(
                f"GPUI patch script {script} content changed (sha256={actual_script_sha}, "
                f"expected={expected_script_sha}); update gpui_exception in {ARCH_POLICY_REL.as_posix()} "
                "through explicit architecture review"
            )

    return {
        "policy": policy,
        "units": units,
        "unit_exceptions": unit_exceptions,
    }


def render_architecture_model_block(arch: dict) -> str:
    policy = arch["policy"]
    layers = policy["layers"]
    units = sorted(
        arch["units"],
        key=lambda u: (layers[u["layer"]]["order"], u["layer"], u["dir"]),
    )
    unit_exceptions = arch["unit_exceptions"]

    lines: list[str] = [
        ARCH_BEGIN_MARKER,
        "",
        "### 3.1 分层单元清单（自动生成，请勿手改）",
        "",
        "| 层级 | 单元路径 | 包名 | 归属域 | Component | 内部正常依赖 | 合规状态 |",
        "|---|---|---|---|---|---|---|",
    ]
    for u in units:
        deps_str = ", ".join(f"`{d}`" for d in u.get("internal_normal_deps", [])) or "—"
        exs = unit_exceptions.get(u["name"], [])
        if exs:
            status_str = "待清理: " + ", ".join(f"`{e['id']}`({e['verdict']})" for e in exs)
        else:
            status_str = "合规"
        lines.append(
            f"| `{u['layer']}` | [`{u['dir']}`](../{u['dir']}) | `{u['name']}` | `{u['owner_domain']}` | `{u['component']}` | {deps_str} | {status_str} |"
        )

    lines.extend([
        "",
        "### 3.2 已登记的待清理违规（自动生成）",
        "",
        "| ID | 来源 | 依赖类型 | 目标 | 违反不变式 | 裁决 | 原因 |",
        "|---|---|---|---|---|---|---|",
    ])
    for ex in policy.get("known_violations", []):
        lines.append(
            f"| `{ex['id']}` | `{ex['from']}` | `{ex['kind']}` | `{ex['target']}` | `{ex['invariant']}` | `{ex['verdict']}` | {ex['reason']} |"
        )

    exception = policy["gpui_exception"]
    lines.extend([
        "",
        "### 3.3 唯一获批的 GPUI 上游补丁例外（I2 / A13，自动生成）",
        "",
        f"- 例外 ID：`{exception['id']}`；范围：{exception['scope']}",
        f"- 上游基线：{exception['upstream']}；维护方式：{exception['maintenance']}",
        f"- 受控清单：[`{exception['manifest']}`](../{exception['manifest']}) (`sha256:{exception['manifest_sha256'][:12]}…`)",
        "- 受控补丁脚本（内容哈希已锁定）：" + "、".join(f"[`{Path(s).name}`](../{s})" for s in exception["allowed_patch_scripts"]),
        f"- 评审规则：{exception['review_rule']}",
        f"- 退出条件：{exception['exit_criteria']}",
        "",
        ARCH_END_MARKER,
    ])
    return "\n".join(lines)


def replace_generated_arch_block(map_text: str, rendered_block: str) -> str:
    start = map_text.find(ARCH_BEGIN_MARKER)
    end = map_text.find(ARCH_END_MARKER)
    if start == -1 or end == -1 or end < start:
        raise ValueError(
            f"{ARCH_MAP_REL.as_posix()} must contain {ARCH_BEGIN_MARKER} ... {ARCH_END_MARKER}"
        )
    end += len(ARCH_END_MARKER)
    return map_text[:start] + rendered_block + map_text[end:]


def collect_repo_markdown_files(repo_root: Path) -> list[Path]:
    files: list[Path] = []
    for candidate in (repo_root / "README.md", repo_root / "AGENTS.md"):
        if candidate.is_file():
            files.append(candidate)
    docs_dir = repo_root / "docs"
    if docs_dir.is_dir():
        files.extend(sorted(docs_dir.rglob("*.md")))
    return files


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
    args = parser.parse_args(argv)

    if not args.generate and not args.check and not args.context and not args.impact:
        args.check = True

    repo_root = args.repo_root.resolve()
    catalog_path = (repo_root / args.catalog) if not args.catalog.is_absolute() else args.catalog
    output_path = (repo_root / args.output) if not args.output.is_absolute() else args.output
    default_output = (repo_root / "docs/product/feature-catalog.md").resolve()

    catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
    validate_catalog(catalog, repo_root)
    if args.context or args.impact:
        if args.generate or args.check:
            parser.error("query options cannot be combined with --generate or --check")
        result = query_context(catalog, args.context) if args.context else query_impact(catalog, args.impact)
        print(json.dumps(result, indent=2, ensure_ascii=False))
        return 0
    rendered = render_feature_catalog_markdown(catalog)

    if args.generate:
        output_path.parent.mkdir(parents=True, exist_ok=True)
        output_path.write_text(rendered, encoding="utf-8")
        print(f"Generated {_display_path(output_path, repo_root)} ({len(catalog['features'])} features)")
        arch = validate_architecture_policy(repo_root, catalog)
        arch_map_path = repo_root / ARCH_MAP_REL
        if output_path.resolve() == default_output and arch_map_path.is_file():
            updated_map = replace_generated_arch_block(
                arch_map_path.read_text(encoding="utf-8"),
                render_architecture_model_block(arch),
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
        arch = validate_architecture_policy(repo_root, catalog)
        arch_map_path = repo_root / ARCH_MAP_REL
        if not arch_map_path.is_file():
            raise SystemExit(f"ERROR: missing architecture map {ARCH_MAP_REL.as_posix()}")
        expected_map = replace_generated_arch_block(
            arch_map_path.read_text(encoding="utf-8"),
            render_architecture_model_block(arch),
        )
        if arch_map_path.read_text(encoding="utf-8") != expected_map:
            raise SystemExit(
                f"ERROR: {ARCH_MAP_REL.as_posix()} generated inventory is out of sync; run --generate"
            )
        check_markdown_links(repo_root, collect_repo_markdown_files(repo_root))
        print(
            f"OK: validated {len(catalog['domains'])} domains, {len(catalog['components'])} components, "
            f"{len(catalog['contracts'])} contracts, {len(catalog['features'])} features, "
            f"{len(arch['units'])} architecture units, and markdown links."
        )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except ValueError as err:
        print(f"VALIDATION ERROR: {err}", file=sys.stderr)
        raise SystemExit(1)
