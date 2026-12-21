#!/usr/bin/env python3
"""Validate and verify Cavetto's SpiderMonkey prebuilt release artifacts.

The manifest is the single source of truth for the pinned mozjs_sys release.
This tool performs three independent checks without modifying source crates:

* manifest validation (target triples, source checksum, release and both Cargo locks);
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
import stat
import sys
import tempfile
import tomllib
from typing import Any
from urllib.request import Request, urlopen

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_MANIFEST = REPO_ROOT / "tools" / "mozjs_prebuilt_manifest.json"
SCHEMA = "cavetto-mozjs-prebuilt/v1"
RELEASES = "https://github.com/servo/mozjs/releases"
# These are the supported *inputs*. iOS consumes the locked source crate
# to disable JIT, so it must never be substituted with a prebuilt binary.
TARGET_TRIPLES = {
    "linux-x86_64": "x86_64-unknown-linux-gnu",
    "windows-x86_64": "x86_64-pc-windows-msvc",
    "macos-aarch64": "aarch64-apple-darwin",
    "android-aarch64": "aarch64-linux-android",
    "ios-aarch64": None,
    "web-wasm32": "wasm32-wasip1",
}
REQUIRED_TARGETS = tuple(TARGET_TRIPLES)
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
ASSET_RE = re.compile(r"^[A-Za-z0-9._+-]+$")


class VerificationError(ValueError):
    """Raised when manifest or artifact verification fails."""


def _unique_fields(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise VerificationError("duplicate JSON field")
    return fields


def _check_cargo_pins(data: dict[str, Any]) -> None:
    expected = (data["version"], "registry+https://github.com/rust-lang/crates.io-index",
                data["targets"]["ios-aarch64"]["sha256"])
    common = None
    for name in ("Cargo.lock", "crates/cavetto-spidermonkey/Cargo.lock"):
        try:
            with (REPO_ROOT / name).open("rb") as source:
                packages = tomllib.load(source).get("package")
        except (OSError, ValueError) as exc:
            raise VerificationError(f"cannot read {name}: {exc}") from exc
        if not isinstance(packages, list) or not all(isinstance(p, dict) for p in packages):
            raise VerificationError(f"{name} has no Cargo package list")

        def package(crate: str) -> dict[str, Any]:
            matches = [p for p in packages if p.get("name") == crate]
            if len(matches) != 1:
                raise VerificationError(f"expected exactly one {crate} in {name}")
            return matches[0]

        adapter = package("cavetto-spidermonkey")
        binding = package("mozjs")
        engine = package("mozjs_sys")
        if tuple(engine.get(k) for k in ("version", "source", "checksum")) != expected:
            raise VerificationError(f"expected exactly the pinned mozjs_sys version and source checksum in {name}")
        # With one resolution per crate, Cargo.lock uses bare dependency names.
        for owner, dependency in ((adapter, "mozjs"), (binding, "mozjs_sys")):
            edges = owner.get("dependencies")
            if not isinstance(edges, list) or edges.count(dependency) != 1:
                raise VerificationError(f"missing or ambiguous {owner['name']} -> {dependency} in {name}")
        if ("source" in adapter or binding.get("source") != expected[1]
                or not isinstance(binding.get("checksum"), str) or not SHA256_RE.fullmatch(binding["checksum"])):
            raise VerificationError(f"expected a local SpiderMonkey adapter and crates.io mozjs in {name}")
        chain = (adapter.get("version"), binding.get("version"), binding["checksum"])
        if not all(isinstance(v, str) and v for v in chain) or (common and chain != common):
            raise VerificationError(f"SpiderMonkey adapter or mozjs resolution differs in {name}")
        common = chain


def load_manifest(path: Path = DEFAULT_MANIFEST) -> dict[str, Any]:
    try:
        data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=_unique_fields)
    except (OSError, UnicodeError, json.JSONDecodeError) as exc:
        raise VerificationError(f"cannot read manifest {path}: {exc}") from exc
    validate_manifest(data)
    _check_cargo_pins(data)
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
    tag = "mozjs-sys-v" + data["version"]
    if data["crate"] != "mozjs_sys" or data["release_tag"] != tag:
        raise VerificationError("manifest must select the mozjs_sys release tag for its version")
    if data["release_url"] != f"{RELEASES}/tag/{tag}":
        raise VerificationError("manifest 'release_url' must match the Servo mozjs release tag")
    if data["download_base"] != f"{RELEASES}/download/{tag}/":
        raise VerificationError("manifest 'download_base' must match the Servo mozjs release tag")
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
        triple = TARGET_TRIPLES[name]
        kind = "prebuilt" if triple else "source"
        if entry["kind"] != kind:
            raise VerificationError(f"target {name}: expected {kind}")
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
        pinned_asset = f"libmozjs-{triple}.tar.gz" if triple else f"mozjs_sys-{data['version']}.crate"
        if asset != pinned_asset:
            raise VerificationError(f"target {name}: expected {pinned_asset}")


def select_targets(manifest: dict[str, Any], requested: list[str] | None) -> list[str]:
    validate_manifest(manifest)
    if not requested:
        return list(REQUIRED_TARGETS)
    unknown = sorted(set(requested) - set(manifest["targets"]))
    if unknown:
        raise VerificationError(f"unknown target(s): {unknown}")
    return list(dict.fromkeys(requested))


def _archive(path: Path) -> tuple[str, int] | None:
    """Return the digest and size of the same regular file. Only absence is optional."""
    try:
        before = path.lstat()
    except FileNotFoundError:
        return None
    if (not stat.S_ISREG(before.st_mode)
            or getattr(before, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
        raise VerificationError(f"expected a regular archive: {path}")

    def open_regular(name, flags):
        return os.open(name, flags | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))

    digest = hashlib.sha256()
    with open(path, "rb", opener=open_regular) as handle:
        info = os.fstat(handle.fileno())
        if not os.path.samestat(before, info):
            raise VerificationError(f"archive replaced before reading: {path}")
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
        after = path.lstat()
        if (not os.path.samestat(info, after) or info.st_size != after.st_size
                or info.st_mtime_ns != after.st_mtime_ns):
            raise VerificationError(f"archive changed during verification: {path}")
    return digest.hexdigest(), info.st_size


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
        try:
            archive = _archive(path)
        except (OSError, VerificationError) as exc:
            results[name] = {"status": "error", "asset": entry["asset"], "error": str(exc)}
            errors.append(str(exc))
            continue
        if archive is None:
            optional_source = allow_source_missing and entry["kind"] == "source"
            if allow_missing or optional_source:
                results[name] = {"status": "missing", "asset": entry["asset"], "path": str(path)}
                continue
            message = f"missing artifact for {name}: {path}"
            results[name] = {"status": "error", "asset": entry["asset"], "error": message}
            errors.append(message)
            continue
        actual, size = archive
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
            "path": str(path), "sha256": actual, "bytes": size,
        }
    return {"ok": not errors, "directory": str(directory), "targets": results, "errors": errors}


def _download_to(url: str, destination: Path, *, timeout: float = 120.0) -> None:
    request = Request(url, headers={"User-Agent": "cavetto-mozjs-prebuilt-verifier/1"})
    with urlopen(request, timeout=timeout) as response, destination.open("xb") as out:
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
        existing = _archive(destination)
        if existing is not None:
            if existing[0] != entry["sha256"]:
                raise VerificationError(
                    f"existing archive hash mismatch for {name}: {destination} (refusing overwrite)"
                )
            continue
        if entry["kind"] == "source":
            continue  # The iOS builder sources this crate via Cargo.
        url = str(manifest["download_base"]) + entry["asset"]
        with tempfile.TemporaryDirectory(dir=directory, suffix=".part") as staging:
            part = Path(staging) / entry["asset"]
            _download_to(url, part)
            archive = _archive(part)
            if archive is None or archive[0] != entry["sha256"]:
                raise VerificationError(
                    f"downloaded archive hash mismatch for {name}: expected {entry['sha256']}"
                )
            # Atomic no-clobber publication. Another build may have filled
            # this cache entry while we were downloading the same release.
            try:
                os.link(part, destination)
            except FileExistsError:
                winner = _archive(destination)
                if winner is None or winner[0] != entry["sha256"]:
                    raise VerificationError(f"conflicting archive for {name} (refusing overwrite)") from None
            else:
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
    validate_manifest(manifest)
    api_url = (
        "https://api.github.com/repos/servo/mozjs/releases/tags/"
        + str(manifest["release_tag"])
    )
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "cavetto-mozjs-prebuilt-verifier/1",
    }
    request = Request(api_url, headers=headers)
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if token:
        request.add_unredirected_header("Authorization", f"Bearer {token}")
    with urlopen(request, timeout=timeout) as response:
        try:
            release = json.loads(response.read(), object_pairs_hook=_unique_fields)
        except (UnicodeError, json.JSONDecodeError) as exc:
            raise VerificationError("invalid release metadata") from exc
    if not isinstance(release, dict) or release.get("tag_name") != manifest["release_tag"]:
        raise VerificationError("remote release tag differs from the pinned release")
    if not isinstance(release.get("assets"), list):
        raise VerificationError("remote release has no asset list")
    assets: dict[str, str] = {}
    for asset in release["assets"]:
        if not isinstance(asset, dict) or not isinstance(asset.get("name"), str):
            raise VerificationError("remote release contains an invalid asset")
        if asset["name"] in assets:
            raise VerificationError("remote release contains a duplicate asset")
        digest = asset.get("digest")
        assets[asset["name"]] = digest[7:] if isinstance(digest, str) and digest.startswith("sha256:") else ""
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
