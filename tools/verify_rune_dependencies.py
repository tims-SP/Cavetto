#!/usr/bin/env python3
"""Verify the unfiltered, locked Cargo graph used to build Rune on all targets."""
from __future__ import annotations

import json
import subprocess
import tomllib
from pathlib import Path

if __package__:
    from .architecture_check import RUNE_UPSTREAM, reject_retired_engine, rune_revision
else:
    from architecture_check import RUNE_UPSTREAM, reject_retired_engine, rune_revision

ROOT = Path(__file__).resolve().parents[1]


def verify_graph(metadata: dict, revision: str) -> None:
    """Require one official Rune and a real direct renderer edge, even under aliases."""
    expected = f"git+{RUNE_UPSTREAM}?rev={revision}#{revision}"
    renderers, runes = [], []
    for package in metadata["packages"]:
        name = package["name"]
        reject_retired_engine(name, "cargo metadata")
        source = package["source"]
        # Local packages have no source, use their path to identify vendored engines.
        reject_retired_engine(source or package["manifest_path"], name)
        if name == "rune" or name.startswith("rune-"):
            if source != expected:
                raise ValueError(f"{name} resolved outside the workspace Rune pin: {source}")
            if name == "rune":
                runes.append(package["id"])
        if name == "cavetto-rune-host-renderer" and package["id"] in metadata["workspace_members"]:
            renderers.append(package["id"])
    if len(renderers) != 1 or len(runes) != 1:
        raise ValueError("expected one workspace renderer and one pinned Rune dependency")
    direct = next((n["deps"] for n in metadata["resolve"]["nodes"] if n["id"] == renderers[0]), [])
    if not any(dep["pkg"] == runes[0] and any(
            kind["kind"] is None and kind["target"] is None for kind in dep["dep_kinds"]
    ) for dep in direct):
        raise ValueError("renderer must use Rune as a normal, all-target dependency")


def main() -> None:
    revision = rune_revision(tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8")))
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1"], cwd=ROOT
    )
    verify_graph(json.loads(metadata), revision)
    # Keep Cargo's target-wide tree visible in CI in addition to the JSON graph check.
    subprocess.run(["cargo", "tree", "--workspace", "--target", "all", "--locked"], cwd=ROOT, check=True)
    print(f"Verified Rune {revision} in the locked workspace graph")


if __name__ == "__main__":
    main()
