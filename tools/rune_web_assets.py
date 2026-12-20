"""Resolve wasm-bindgen's generated browser modules without packaging stale builds."""
from __future__ import annotations

import hashlib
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


# wasm-bindgen also emits modules for Rust features removed by dead-code
# elimination. These are the exact bytes in the corresponding upstream crates.
# Unreachable files are never added to the package's import graph.
RUNE_UNUSED_REVISION = "dbc123fea7ed079d32b496bfdcfea5623bf8735a"
RUNE_UNUSED_MODULES = {
    "rune/src/platform/web/wasm_worker.js": "e90de530d1ee8902ffb21e111e738656a34393132facf12050989f815f653634",
    "rune-image/src/persistent/idb.js": "247d06a676fda685d91497131f9c47d614cd2dbaf8164fbed0c549d6f0bd4bda",
    "rune-image/src/transform/web.js": "8503a67d3e94f88127bedb59fcc72d0d4a34a1653ef01bffca2eb190594a81e1",
    "rune-text-fonts/src/fonts/collate/web.js": "d988322f08bcd95f0255859b62b7f7cc32cd9552d26e8bc95cd0299b3c716db4",
}


def generated_module(root: Path, relative: Path, imported: set[Path], revision: str) -> bool:
    """Admit linked modules and verified siblings of this exact binding only."""
    if relative in imported:
        return True
    if (revision != RUNE_UNUSED_REVISION or len(relative.parts) < 3 or relative.parts[0] != "snippets"
            or not any(path.parts[:2] == relative.parts[:2] for path in imported)):
        return False
    crate, separator, suffix = relative.parts[1].rpartition("-")
    if not separator or not re.fullmatch("[0-9a-f]{16}", suffix):
        return False
    digest = RUNE_UNUSED_MODULES.get("/".join((crate, *relative.parts[2:])))
    if not digest or any((root / path).is_symlink() for path in (*relative.parents, relative)):
        return False
    path = root / relative
    return path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == digest


def copy_rune_assets(source: Path, dest: Path, binding: str = HOST) -> None:
    """Stage the same checked host, modules, full fonts and license in each package."""
    required = [Path(f"{binding}.js"), Path(f"{binding}_bg.wasm"), *map(Path, FONTS)]
    if binding == HOST:
        required.append(Path("cavetto_spidermonkey.wasm"))
    for rel in (*required, *sorted(snippets(source, binding))):
        asset = _asset(source, rel)
        (dest / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(asset, dest / rel)
