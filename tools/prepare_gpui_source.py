#!/usr/bin/env python3
"""Canonical upstream Zed GPUI source preparation and verification tool (G0).

Reads `tools/upstream/gpui.toml`, optionally fetches/checkouts the pinned Zed
commit SHA into `.zed-source`, validates the checked-out commit SHA, applies
ordered patch profiles (`base`, `android`, `macos-ci`, `apple-present`), and
verifies patch postconditions idempotently.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys
import tomllib

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_MANIFEST = REPO_ROOT / "tools" / "upstream" / "gpui.toml"


def load_manifest(path: Path) -> dict:
    with path.open("rb") as f:
        data = tomllib.load(f)
    for key in ("repository", "tag", "commit", "checkout_dir"):
        if not data.get(key):
            raise ValueError(f"Manifest {path} missing required field '{key}'")
    commit = str(data["commit"])
    if len(commit) != 40 or any(c not in "0123456789abcdef" for c in commit.lower()):
        raise ValueError(f"Manifest {path} commit must be a 40-char hex SHA, got {commit!r}")
    return data


def git_rev_parse_head(source_dir: Path) -> str:
    res = subprocess.run(
        ["git", "-C", str(source_dir), "rev-parse", "--verify", "HEAD^{commit}"],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        raise RuntimeError(
            f"Unable to read git HEAD in {source_dir}: {res.stderr.strip() or res.stdout.strip()}"
        )
    return res.stdout.strip()


def ensure_source_checkout(source_dir: Path, repository: str, commit: str, fetch: bool) -> str:
    if not source_dir.exists():
        if not fetch:
            raise RuntimeError(
                f"GPUI source directory {source_dir} does not exist (pass --fetch to clone {commit})"
            )
        source_dir.mkdir(parents=True, exist_ok=True)
        subprocess.check_call(["git", "-C", str(source_dir), "init"])
        subprocess.check_call(["git", "-C", str(source_dir), "remote", "add", "origin", repository])

    if not (source_dir / ".git").exists():
        raise RuntimeError(f"GPUI source directory {source_dir} is not a git checkout")

    head_ok = True
    try:
        actual = git_rev_parse_head(source_dir)
    except RuntimeError:
        actual = ""
        head_ok = False

    if not head_ok or actual != commit:
        if not fetch:
            raise RuntimeError(
                f"GPUI source commit mismatch in {source_dir}: expected {commit}, got {actual or '<none>'}"
            )
        subprocess.check_call(
            ["git", "-C", str(source_dir), "fetch", "--depth=1", "--no-tags", "origin", commit]
        )
        resolved = subprocess.check_output(
            ["git", "-C", str(source_dir), "rev-parse", "--verify", f"{commit}^{{commit}}"],
            text=True,
        ).strip()
        if resolved != commit:
            raise RuntimeError(f"Fetched commit {resolved} != pinned commit {commit}")
        subprocess.check_call(["git", "-C", str(source_dir), "checkout", "--force", commit])
        subprocess.check_call(["git", "-C", str(source_dir), "clean", "-ffdx"])
        actual = git_rev_parse_head(source_dir)
        if actual != commit:
            raise RuntimeError(f"Post-checkout commit {actual} != pinned commit {commit}")
    return actual


def resolve_patch_ids(manifest: dict, profiles: list[str]) -> list[str]:
    profile_map = manifest.get("profiles", {})
    patch_map = {p["id"]: p for p in manifest.get("patches", [])}
    selected: list[str] = []
    for raw in profiles:
        for name in [part.strip() for part in raw.split(",") if part.strip()]:
            if name in profile_map:
                items = profile_map[name]
            elif name in patch_map:
                items = [name]
            else:
                raise ValueError(f"Unknown GPUI patch/profile '{name}'")
            for pid in items:
                if pid not in selected:
                    selected.append(pid)
    ordered = [p["id"] for p in manifest.get("patches", []) if p["id"] in selected]
    return ordered


def verify_postconditions(source_dir: Path, patch: dict) -> None:
    for cond in patch.get("postconditions", []):
        rel_path = cond["path"]
        needle = cond["contains"]
        target_file = source_dir / rel_path
        if not target_file.is_file():
            raise RuntimeError(
                f"Patch '{patch['id']}' postcondition failed: missing file {target_file}"
            )
        text = target_file.read_text(encoding="utf-8")
        if needle not in text:
            raise RuntimeError(
                f"Patch '{patch['id']}' postcondition failed: {rel_path} missing {needle!r}"
            )


def apply_and_verify(
    manifest_path: Path,
    source_dir_override: Path | None,
    profiles: list[str],
    fetch: bool,
    verify_only: bool,
    repo_root: Path = REPO_ROOT,
) -> dict:
    manifest = load_manifest(manifest_path)
    source_dir = source_dir_override or (repo_root / manifest["checkout_dir"])
    pinned_commit = str(manifest["commit"])

    actual_commit = ensure_source_checkout(
        source_dir, str(manifest["repository"]), pinned_commit, fetch=fetch
    )

    patch_ids = resolve_patch_ids(manifest, profiles or ["base"])
    patch_map = {p["id"]: p for p in manifest.get("patches", [])}

    applied: list[str] = []
    for pid in patch_ids:
        patch = patch_map[pid]
        if patch.get("target_sha") != pinned_commit:
            raise RuntimeError(
                f"Patch '{pid}' targets SHA {patch.get('target_sha')} != manifest SHA {pinned_commit}"
            )
        if not verify_only:
            script_path = repo_root / patch["script"]
            if not script_path.is_file():
                raise RuntimeError(f"Patch script missing: {script_path}")
            target_arg = source_dir / patch["target_arg"]
            subprocess.check_call([sys.executable, str(script_path), str(target_arg)])
            applied.append(pid)
        verify_postconditions(source_dir, patch)

    return {
        "status": "ok",
        "repository": manifest["repository"],
        "tag": manifest["tag"],
        "commit": actual_commit,
        "source_dir": str(source_dir),
        "profiles": profiles or ["base"],
        "patches_verified": patch_ids,
        "patches_executed": applied,
        "verify_only": verify_only,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Prepare and verify pinned Zed GPUI source.")
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument("--source-dir", type=Path, default=None)
    parser.add_argument(
        "--profile",
        action="append",
        default=[],
        help="Patch profile or id (base, android, macos-ci, apple-present); repeatable/comma-separated",
    )
    parser.add_argument("--fetch", action="store_true", help="Clone/fetch pinned commit if missing")
    parser.add_argument("--verify-only", action="store_true", help="Verify SHA and postconditions only")
    args = parser.parse_args()

    try:
        result = apply_and_verify(
            manifest_path=args.manifest,
            source_dir_override=args.source_dir,
            profiles=args.profile,
            fetch=args.fetch,
            verify_only=args.verify_only,
        )
    except Exception as exc:
        print(f"GPUI_PREPARE_ERROR: {exc}", file=sys.stderr)
        return 1

    print(f"GPUI_PREPARE_OK: {json.dumps(result)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
