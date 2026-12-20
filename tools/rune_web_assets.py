"""Resolve wasm-bindgen's generated browser modules without packaging stale builds."""
from __future__ import annotations

import hashlib
import os
import re
import shutil
import sys
from pathlib import Path

HOST = "cavetto_rune_web_host"
BUILD_DIR = re.compile(r"web-build-[a-zA-Z0-9]{6}")
BENCH = "cavetto_bench_web"
FONTS = ("Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf", "Inter-LICENSE.txt")
VIDEO = ("cavetto_video.wasm", "cavetto_video.LICENSE.txt", "cavetto_video.RELINK.txt")
# wasm-bindgen emits ES imports with the source path in a quoted literal.
IMPORT = re.compile(r"""\b(?:from\s*|import\s*(?:\(\s*)?)["'](\.[^"']*)["']""")


def binding_directory(relative: Path) -> Path | None:
    """Return the live or in-flight output root for a repository-relative path."""
    parts = relative.parts
    if parts and parts[0] == "pkg":
        return Path("pkg")
    if len(parts) >= 3 and parts[0] == ".cavetto":
        if parts[1] == "web-binding-previous":
            return Path(*parts[:2])
        if BUILD_DIR.fullmatch(parts[1]) and parts[2] in ("pkg", "retired"):
            return Path(*parts[:3])
    return None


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


def video_assets(root: Path) -> tuple[Path, ...]:
    """Legacy browser-only kits have none. A static decoder always ships with its notices."""
    if not any((root / name).exists() or (root / name).is_symlink() for name in VIDEO):
        return ()
    for name in VIDEO:
        path = _asset(root, Path(name))
        if name.endswith(".txt") and not path.read_text(encoding="utf-8").strip():
            raise ValueError(f"Missing video notice: {name}")
    return tuple(map(Path, VIDEO))


def copy_rune_assets(source: Path, dest: Path, binding: str = HOST) -> None:
    """Stage the same checked host, modules, full fonts and license in each package."""
    required = [Path(f"{binding}.js"), Path(f"{binding}_bg.wasm"), *map(Path, FONTS)]
    if binding == HOST:
        required.append(Path("cavetto_spidermonkey.wasm"))
        required.extend(video_assets(source))
    for rel in (*required, *sorted(snippets(source, binding))):
        asset = _asset(source, rel)
        (dest / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(asset, dest / rel)


# Only the repository developer launcher publishes whole directories. Kits
# consume the same files through copy_rune_assets and never run a compiler.
GENERATED = {HOST + suffix for suffix in (".js", ".d.ts", "_bg.wasm", "_bg.wasm.d.ts")}
GENERATED.update((*FONTS, *VIDEO, "cavetto_spidermonkey.wasm", "snippets"))


def _files(root: Path):
    """Do not follow links, including links in stale, unused snippet trees."""
    if root.is_symlink() or not root.is_dir():
        raise ValueError(f"Expected a real Web asset directory: {root}")
    for item in root.iterdir():
        if item.is_symlink():
            raise ValueError(f"Symbolic link in Web assets: {item}")
        if item.is_dir():
            yield from _files(item)
        elif item.is_file():
            yield item
        else:
            raise ValueError(f"Not a regular Web asset: {item}")


def verify_binding(root: Path, revision: str) -> None:
    files = {path.relative_to(root) for path in _files(root)}
    video_assets(root)
    for name in (HOST + ".js", HOST + "_bg.wasm", "cavetto_spidermonkey.wasm", *FONTS):
        _asset(root, Path(name))
    imports = snippets(root)
    if not imports:
        raise ValueError("Rune binding has no generated imports")
    for path in files:
        if path.parts[0] == "snippets":
            if not generated_module(root, path, imports, revision):
                raise ValueError(f"Unexpected or modified generated Web module: {path}")
        elif str(path) not in GENERATED and path.suffix in (".js", ".cjs", ".mjs", ".ts", ".wasm"):
            raise ValueError(f"Unexpected Web module: {path}")


def _exchange(left: Path, right: Path) -> bool:
    """Swap the entire live binding in one syscall where supported by Linux."""
    if sys.platform != "linux":
        return False
    import ctypes
    import errno

    exchange = getattr(ctypes.CDLL(None, use_errno=True), "renameat2", None)
    if exchange is None:
        return False
    exchange.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint]
    exchange.restype = ctypes.c_int
    at_fdcwd, rename_exchange = -100, 2
    if exchange(at_fdcwd, os.fsencode(left), at_fdcwd, os.fsencode(right), rename_exchange) == 0:
        return True
    error = ctypes.get_errno()
    if error in (errno.ENOSYS, errno.EOPNOTSUPP):
        return False
    raise OSError(error, f"Unable to exchange Web assets: {os.strerror(error)}")


def recover_binding(root: Path) -> None:
    """Restore interrupted two-step installs before inspecting the live tree."""
    state, live = root / ".cavetto", root / "pkg"
    if state.is_symlink() or not state.is_dir():
        raise ValueError(f"Expected a private development directory: {state}")
    previous = state / "web-binding-previous"
    for directory in (previous, live):
        if directory.exists() or directory.is_symlink():
            list(_files(directory))
    if previous.exists() and not live.exists():
        previous.rename(live)


def publish_binding(root: Path, staging: Path, revision: str) -> None:
    """Publish exactly one validated generation under the developer launcher lock."""
    recover_binding(root)
    state, live = root / ".cavetto", root / "pkg"
    if (staging.parent != state or not BUILD_DIR.fullmatch(staging.name)
            or staging.is_symlink() or not staging.is_dir()):
        raise ValueError("Expected a private Web build staging directory")
    candidate = staging / "pkg"
    verify_binding(candidate, revision)
    if not live.exists():
        candidate.rename(live)
        return
    if not (candidate / VIDEO[0]).exists() and any((live / entry).exists() for entry in VIDEO):
        raise ValueError("Rebuild the video decoder before replacing the active Web Preview")
    # pkg/ can also hold user files. Preserve them and reject foreign code
    # instead of deleting it, importing it, or following a link into it.
    for entry in live.iterdir():
        if entry.name in GENERATED and entry.is_dir() != (entry.name == "snippets"):
            raise ValueError(f"Unexpected file type at Web output path: {entry}")
        if entry.name not in GENERATED:
            target = candidate / entry.name
            if target.exists():
                raise ValueError(f"Output collides with an unrelated file: {entry}")
            if entry.is_dir():
                shutil.copytree(entry, target, symlinks=True)
            else:
                shutil.copy2(entry, target, follow_symlinks=False)
    verify_binding(candidate, revision)
    if _exchange(candidate, live):
        return
    # Platforms without directory exchange use a recoverable pair of moves.
    # An interrupted install leaves the previous directory at a known path.
    previous = state / "web-binding-previous"
    if previous.exists():
        previous.rename(staging / "retired")
    live.rename(previous)
    try:
        candidate.rename(live)
    except BaseException:
        previous.rename(live)
        raise


def _main() -> None:
    import argparse
    import tomllib

    parser = argparse.ArgumentParser(description="Publish a verified local Web Preview build")
    operation = parser.add_mutually_exclusive_group(required=True)
    operation.add_argument("--recover", action="store_true")
    operation.add_argument("--publish", type=Path)
    args = parser.parse_args()
    root = Path.cwd()
    if args.recover:
        recover_binding(root)
        return
    with (root / "Cargo.toml").open("rb") as source:
        revision = tomllib.load(source)["workspace"]["dependencies"]["rune"]["rev"]
    publish_binding(root, args.publish, revision)


if __name__ == "__main__":
    _main()
