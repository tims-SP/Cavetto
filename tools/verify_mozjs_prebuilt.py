#!/usr/bin/env python3
"""Validate and verify Cavetto's SpiderMonkey prebuilt release artifacts.

The manifest is the single source of truth for the pinned mozjs_sys release.
This tool performs three independent checks without modifying source crates:

* manifest validation (targets, asset names, SHA-256 syntax);
* local archive verification (streaming SHA-256, no extraction);
* optional remote release verification (compare manifest against GitHub digests).

It can also download missing archives into a cache directory, verifying the
SHA-256 before atomically placing the file in the cache.
"""
from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import tempfile
from typing import Any
from urllib.request import Request, urlopen

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_MANIFEST = REPO_ROOT / "tools" / "mozjs_prebuilt_manifest.json"
SCHEMA = "cavetto-mozjs-prebuilt/v1"
REQUIRED_TARGETS = (
    "linux-x86_64",
    "windows-x86_64",
    "macos-aarch64",
    "android-aarch64",
    "ios-aarch64",
    "web-wasm32",
)
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
ASSET_RE = re.compile(r"^[A-Za-z0-9._+-]+$")


class VerificationError(ValueError):
    """Raised when manifest or artifact verification fails."""


def load_manifest(path: Path = DEFAULT_MANIFEST) -> dict[str, Any]:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise VerificationError(f"cannot read manifest {path}: {exc}") from exc
    validate_manifest(data)
    return data


def validate_manifest(data: dict[str, Any]) -> None:
    expected = {
        "schema", "crate", "version", "release_tag",
        "release_url", "download_base", "targets",
    }
    if not isinstance(data, dict) or set(data) != expected:
        keys = sorted(data) if isinstance(data, dict) else type(data).__name__
        raise VerificationError(f"manifest must contain exactly {sorted(expected)}; got {keys}")
    if data["schema"] != SCHEMA:
        raise VerificationError(f"unsupported manifest schema: {data['schema']!r}")
    for key in ("crate", "version", "release_tag", "release_url", "download_base"):
        value = data[key]
        if not isinstance(value, str) or not value.strip():
            raise VerificationError(f"manifest '{key}' must be a non-empty string")
    for key in ("release_url", "download_base"):
        if not str(data[key]).startswith("https://"):
            raise VerificationError(f"manifest '{key}' must use https://")
    if not str(data["download_base"]).endswith("/"):
        raise VerificationError("manifest 'download_base' must end with '/'")
    if not str(data["release_url"]).rstrip("/").endswith("/" + str(data["release_tag"])):
        raise VerificationError("manifest 'release_url' must end with the release tag")
    targets = data["targets"]
    if not isinstance(targets, dict):
        raise VerificationError("manifest 'targets' must be an object")
    missing = [t for t in REQUIRED_TARGETS if t not in targets]
    extra = [t for t in targets if t not in REQUIRED_TARGETS]
    if missing:
        raise VerificationError(f"manifest missing targets: {missing}")
    if extra:
        raise VerificationError(f"manifest has unexpected targets: {extra}")
    seen_assets: set[str] = set()
    for name in REQUIRED_TARGETS:
        entry = targets[name]
        if not isinstance(entry, dict) or set(entry) != {"kind", "asset", "sha256"}:
            raise VerificationError(f"target {name}: entry must have exact keys kind/asset/sha256")
        if entry["kind"] not in ("prebuilt", "source"):
            raise VerificationError(f"target {name}: kind must be 'prebuilt' or 'source'")
        asset = entry["asset"]
        if not isinstance(asset, str) or not ASSET_RE.fullmatch(asset):
            raise VerificationError(f"target {name}: unsafe asset name {asset!r}")
        digest = entry["sha256"]
        if not isinstance(digest, str) or not SHA256_RE.fullmatch(digest):
            raise VerificationError(f"target {name}: invalid sha256 {digest!r}")
        if entry["kind"] == "prebuilt":
            if asset in seen_assets:
                raise VerificationError(f"duplicate prebuilt asset {asset!r}")
            seen_assets.add(asset)


def select_targets(manifest: dict[str, Any], requested: list[str] | None) -> list[str]:
    if not requested:
        return list(REQUIRED_TARGETS)
    unknown = sorted(set(requested) - set(manifest["targets"]))
    if unknown:
        raise VerificationError(f"unknown target(s): {unknown}")
    return list(dict.fromkeys(requested))


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify_archives(
    manifest: dict[str, Any],
    directory: Path,
    *,
    targets: list[str] | None = None,
    allow_missing: bool = False,
    allow_source_missing: bool = False,
) -> dict[str, Any]:
    selected = select_targets(manifest, targets)
    results: dict[str, Any] = {}
    errors: list[str] = []
    for name in selected:
        entry = manifest["targets"][name]
        path = directory / entry["asset"]
        if not path.is_file():
            optional_source = allow_source_missing and entry["kind"] == "source"
            if allow_missing or optional_source:
                results[name] = {"status": "missing", "asset": entry["asset"], "path": str(path)}
                continue
            message = f"missing artifact for {name}: {path}"
            results[name] = {"status": "error", "asset": entry["asset"], "error": message}
            errors.append(message)
            continue
        actual = sha256_file(path)
        if actual != entry["sha256"]:
            message = (
                f"sha256 mismatch for {name} ({path}): expected {entry['sha256']}, got {actual}"
            )
            results[name] = {
                "status": "error", "asset": entry["asset"], "path": str(path),
                "expected_sha256": entry["sha256"], "actual_sha256": actual,
            }
            errors.append(message)
            continue
        results[name] = {
            "status": "verified", "kind": entry["kind"], "asset": entry["asset"],
            "path": str(path), "sha256": actual, "bytes": path.stat().st_size,
        }
    return {"ok": not errors, "directory": str(directory), "targets": results, "errors": errors}


def _download_to(url: str, destination: Path, *, timeout: float = 120.0) -> None:
    request = Request(url, headers={"User-Agent": "cavetto-mozjs-prebuilt-verifier/1"})
    with urlopen(request, timeout=timeout) as response, destination.open("wb") as out:
        while True:
            chunk = response.read(1024 * 1024)
            if not chunk:
                break
            out.write(chunk)


def fetch_archives(
    manifest: dict[str, Any],
    directory: Path,
    *,
    targets: list[str] | None = None,
    allow_source_missing: bool = False,
) -> dict[str, Any]:
    """Download missing prebuilt archives and verify every selected archive."""
    selected = select_targets(manifest, targets)
    directory.mkdir(parents=True, exist_ok=True)
    downloaded: list[str] = []
    for name in selected:
        entry = manifest["targets"][name]
        destination = directory / entry["asset"]
        if entry["kind"] == "source":
            if allow_source_missing and not destination.is_file():
                continue
            if destination.is_file():
                actual = sha256_file(destination)
                if actual != entry["sha256"]:
                    raise VerificationError(f"existing source archive hash mismatch: {destination}")
                continue
            continue
        if destination.is_file():
            if sha256_file(destination) == entry["sha256"]:
                continue
            raise VerificationError(
                f"existing archive hash mismatch for {name}: {destination} (refusing overwrite)"
            )
        url = str(manifest["download_base"]) + entry["asset"]
        fd, part_name = tempfile.mkstemp(prefix=f".{entry['asset']}.", suffix=".part", dir=directory)
        os.close(fd)
        part = Path(part_name)
        try:
            _download_to(url, part)
            actual = sha256_file(part)
            if actual != entry["sha256"]:
                raise VerificationError(
                    f"downloaded archive hash mismatch for {name}: expected {entry['sha256']}, got {actual}"
                )
            os.replace(part, destination)
        finally:
            if part.exists():
                part.unlink()
        downloaded.append(name)
    result = verify_archives(
        manifest, directory, targets=targets, allow_source_missing=allow_source_missing
    )
    result["downloaded"] = downloaded
    return result


def check_remote_manifest(
    manifest: dict[str, Any], *, timeout: float = 30.0
) -> dict[str, Any]:
    """Compare manifest prebuilt digests with GitHub's release asset digests."""
    api_url = (
        "https://api.github.com/repos/servo/mozjs/releases/tags/"
        + str(manifest["release_tag"])
    )
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "cavetto-mozjs-prebuilt-verifier/1",
    }
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = Request(api_url, headers=headers)
    with urlopen(request, timeout=timeout) as response:
        release = json.loads(response.read().decode("utf-8"))
    assets: dict[str, str] = {}
    for asset in release.get("assets", []):
        digest = asset.get("digest")
        if isinstance(digest, str) and digest.startswith("sha256:"):
            assets[asset["name"]] = digest.removeprefix("sha256:")
    results: dict[str, Any] = {}
    errors: list[str] = []
    for name in REQUIRED_TARGETS:
        entry = manifest["targets"][name]
        if entry["kind"] != "prebuilt":
            results[name] = {"status": "not_applicable", "kind": "source"}
            continue
        actual = assets.get(entry["asset"])
        if actual != entry["sha256"]:
            message = (
                f"remote digest mismatch for {name} ({entry['asset']}): "
                f"manifest {entry['sha256']}, release {actual}"
            )
            results[name] = {"status": "error", "asset": entry["asset"], "error": message}
            errors.append(message)
        else:
            results[name] = {"status": "verified", "asset": entry["asset"], "sha256": actual}
    return {"ok": not errors, "release_url": manifest["release_url"], "targets": results, "errors": errors}


def build_report(manifest_path: Path, checks: dict[str, Any]) -> dict[str, Any]:
    return {
        "schema": "cavetto-mozjs-prebuilt-report/v1",
        "generated_at": dt.datetime.now(dt.timezone.utc).isoformat(),
        "manifest": str(manifest_path),
        "checks": checks,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument("--verify-dir", type=Path, help="verify archives in this directory")
    parser.add_argument("--fetch-dir", type=Path, help="download missing prebuilt archives into this directory")
    parser.add_argument("--target", action="append", dest="targets", help="limit to a target (repeatable)")
    parser.add_argument("--remote", action="store_true", help="compare manifest with GitHub release digests")
    parser.add_argument("--allow-missing", action="store_true", help="allow absent archives during verification")
    parser.add_argument("--allow-source-missing", action="store_true", help="allow absent iOS source tarball")
    parser.add_argument("--report", type=Path, help="write a JSON report")
    args = parser.parse_args(argv)

    try:
        manifest = load_manifest(args.manifest)
        checks: dict[str, Any] = {"manifest": {"ok": True, "targets": list(manifest["targets"])}}
        failures: list[str] = []
        if args.remote:
            remote = check_remote_manifest(manifest)
            checks["remote"] = remote
            failures.extend(remote["errors"])
        if args.fetch_dir:
            fetched = fetch_archives(
                manifest, args.fetch_dir, targets=args.targets,
                allow_source_missing=args.allow_source_missing,
            )
            checks["verify"] = fetched
            failures.extend(fetched["errors"])
        elif args.verify_dir:
            verified = verify_archives(
                manifest, args.verify_dir, targets=args.targets,
                allow_missing=args.allow_missing,
                allow_source_missing=args.allow_source_missing,
            )
            checks["verify"] = verified
            failures.extend(verified["errors"])
        if args.report:
            args.report.parent.mkdir(parents=True, exist_ok=True)
            args.report.write_text(
                json.dumps(build_report(args.manifest, checks), ensure_ascii=False, indent=2) + "\n",
                encoding="utf-8",
            )
        if failures:
            for failure in failures:
                print(f"ERROR: {failure}", file=sys.stderr)
            return 1
        print(json.dumps(checks, ensure_ascii=False, sort_keys=True))
        return 0
    except (VerificationError, OSError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())