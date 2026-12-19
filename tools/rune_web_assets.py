"""Resolve wasm-bindgen's generated browser modules without packaging stale builds."""
from __future__ import annotations

import re
import shutil
from pathlib import Path

HOST = "cavetto_rune_web_host"
BENCH = "cavetto_bench_web"
FONTS = ("Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf", "Inter-LICENSE.txt")
# wasm-bindgen emits ES imports with the source path in a quoted literal.
IMPORT = re.compile(r"""\b(?:from\s*|import\s*(?:\(\s*)?)["'](\.[^"']*)["']""")


def _asset(root: Path, rel: Path) -> Path:
    path = root / rel
    if any((root / part).is_symlink() for part in (*rel.parents, rel)):
        raise ValueError(f"Symbolic link in generated Web asset: {path}")
    if not path.is_file() or path.stat().st_size == 0:
        raise ValueError(f"Missing or empty Web asset: {path}")
    if rel.suffix == ".wasm":
        with path.open("rb") as stream:
            if stream.read(8) != b"\x00asm\x01\x00\x00\x00":
                raise ValueError(f"Invalid WASM header: {path}")
    return path


def snippets(root: Path, binding: str = HOST) -> set[Path]:
    """Return only the snippet modules reachable from this exact binding."""
    pending = [Path(f"{binding}.js")]
    seen = set()
    while pending:
        module = pending.pop()
        text = _asset(root, module).read_text(encoding="utf-8")
        for spec in IMPORT.findall(text):
            rel = module.parent / spec
            if ("\\" in spec or not spec.startswith("./") or ".." in rel.parts
                    or rel.parts[:1] != ("snippets",) or rel.suffix != ".js"):
                raise ValueError(f"Unexpected generated import {spec!r} in {module}")
            if rel not in seen:
                seen.add(rel)
                pending.append(rel)
    return seen


def copy_rune_assets(source: Path, dest: Path, binding: str = HOST) -> None:
    """Stage the same checked host, modules, full fonts and license in each package."""
    required = [Path(f"{binding}.js"), Path(f"{binding}_bg.wasm"), *map(Path, FONTS)]
    if binding == HOST:
        required.append(Path("cavetto_spidermonkey.wasm"))
    for rel in (*required, *sorted(snippets(source, binding))):
        asset = _asset(source, rel)
        (dest / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(asset, dest / rel)
