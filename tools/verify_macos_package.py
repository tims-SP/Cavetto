#!/usr/bin/env python3
"""Inspect existing macOS packages without executing them (FTR-PLT-001).

Usage: python3 tools/verify_macos_package.py --layout core|interactive|app
       --path PACKAGE --arches arm64[,x86_64]
This portable gate checks paths, modes, headers and external resources only.
It does not establish native execution, embedded-resource correctness or signing.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import struct
import sys
from xml.parsers.expat import ExpatError

if __package__:
    from . import package_core, package_interactive, verify_package
else:
    import package_core
    import package_interactive
    import verify_package

CORE_APPS = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
             "home", "images", "books", "video", "uikit-showcase")
NOTICES = ("README.txt", "FFmpeg.LICENSE.txt", "FFmpeg.RELINK.txt", "miniaudio.LICENSE.txt")


def required_file(root: Path, relative: str, executable=False) -> Path:
    """Reject redirects and mode-bit unreadability even when inspecting as root."""
    path = root / relative
    for directory in (root, *[root / p for p in Path(relative).parents if p != Path('.')]):
        if (directory.is_symlink() or not directory.is_dir()
                or not directory.stat().st_mode & 0o111 or not os.access(directory, os.X_OK)):
            raise ValueError(f"Missing, redirected or unsearchable directory: {directory}")
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Missing or redirected file: {relative}")
    mode = path.stat().st_mode
    if not stat.S_ISREG(mode) or not mode & 0o444 or not os.access(path, os.R_OK):
        raise ValueError(f"Unreadable file: {relative}")
    if executable and (not mode & 0o111 or not os.access(path, os.X_OK)):
        raise ValueError(f"Not executable: {relative}")
    if not path.stat().st_size:
        raise ValueError(f"Empty file: {relative}")
    return path


def macos_target(stream, relative: str) -> None:
    """Inspect the platform of each slice already bounded by _macho_slices."""
    stream.seek(0)
    header = stream.read(72)
    magic, count = struct.unpack_from(">II", header)
    if magic in (0xCAFEBABE, 0xCAFEBABF):
        stride, fmt = (20, ">I") if magic == 0xCAFEBABE else (32, ">Q")
        offsets = [struct.unpack_from(fmt, header, 16 + i * stride)[0] for i in range(count)]
    else:
        offsets = [0]

    for offset in offsets:
        stream.seek(offset + 16)
        commands, remaining = struct.unpack("<II", stream.read(8))
        position = offset + 32
        macos = False
        for _ in range(commands):
            if remaining < 8:
                raise ValueError(f"Truncated Mach-O load command: {relative}")
            stream.seek(position)
            cmd, size = struct.unpack("<II", stream.read(8))
            if size < 8 or size % 8 or size > remaining:
                raise ValueError(f"Invalid Mach-O load command size: {relative}")
            if cmd == 0x32:  # LC_BUILD_VERSION
                if size < 24:
                    raise ValueError(f"Truncated Mach-O build version: {relative}")
                platform, _, _, tools = struct.unpack("<4I", stream.read(16))
                if platform != 1 or size != 24 + tools * 8:
                    raise ValueError(f"Expected macOS build version: {relative}")
                macos = True
            elif cmd == 0x24 and size == 16:  # LC_VERSION_MIN_MACOSX
                macos = True
            elif cmd in (0x24, 0x25, 0x2F, 0x30):
                raise ValueError(f"Invalid macOS minimum version command: {relative}")
            position += size
            remaining -= size
        if remaining or not macos:
            raise ValueError(f"Expected macOS platform in Mach-O: {relative}")


def binary(root: Path, relative: str, arches: list[str]) -> None:
    path = required_file(root, relative, executable=True)
    with path.open('rb') as stream:
        actual = verify_package._macho_slices(stream, path.stat().st_size)
        macos_target(stream, relative)
    if sorted(actual) != sorted(arches):
        raise ValueError(f"Mach-O architecture mismatch for {relative}: {actual}, expected {arches}")


def command(root: Path, name: str, expected: str) -> None:
    # Compare against the producer's current template rather than evaluating an
    # untrusted shell program or trying to infer arbitrary shell path semantics.
    path = required_file(root, name, executable=True)
    if path.read_bytes() != expected.encode('utf-8'):
        raise ValueError(f"Unexpected launch command or resource path: {name}")


def bundle(root: Path, name: str, debug=False) -> None:
    script = required_file(root, f"dist/{name}.js")
    manifest = required_file(root, f"dist/{name}.js.manifest.json")
    if debug:
        required_file(root, f"dist/{name}.js.map")
        _, metadata = package_core.verified_bundle(script)
        if (metadata.get('artifact_id') != name.removesuffix('.debug') + ':debug'
                or metadata.get('build_profile') != 'debug'
                or metadata.get('sourcemap_file') != script.name + '.map'):
            raise ValueError(f"Expected debug bundle and source map: {name}")
        return

    # The generic verifier follows a declared map. Release bundles must never
    # open one, and Sources::load binds the manifest to its exact launch slot.
    metadata = json.loads(manifest.read_bytes())
    if (not isinstance(metadata, dict) or metadata.get('artifact_id') != name + ':release'
            or metadata.get('build_profile') != 'release'
            or metadata.get('sourcemap_file') is not None
            or metadata.get('sourcemap_digest') is not None):
        raise ValueError(f"Expected release bundle: {name}")
    if metadata.get('artifact_digest') != hashlib.sha256(script.read_bytes()).hexdigest():
        raise ValueError(f"Invalid bundle digest: {name}")


def verify(root: Path, layout: str, arches: list[str]) -> dict:
    if not arches or len(set(arches)) != len(arches) or set(arches) - {'arm64', 'x86_64'}:
        raise ValueError('Expected distinct arm64 and/or x86_64 architectures')
    if layout not in ('core', 'interactive', 'app'):
        raise ValueError(f'Unknown macOS layout: {layout}')
    # Do not resolve away a redirected package root.
    root = Path(os.path.abspath(root))
    if root.is_symlink() or root.resolve() != root:
        raise ValueError('Redirected package root')
    if layout == 'core':
        for name in ('cavetto-dev', 'cavetto-dev-host'):
            binary(root, 'bin/' + name, arches)
        for motion in (False, True):
            name, text = package_core.launcher('macos', motion)
            command(root, name, text)
        required_file(root, 'apps/foundation/welcome.xml')
        required_file(root, 'README.txt')
        for name in CORE_APPS:
            bundle(root, name)
    elif layout == 'interactive':
        for name in ('cavetto-dev', 'cavetto-dev-host'):
            binary(root, name, arches)
        command(root, 'run-interactive.command', package_interactive.UNIX)
        required_file(root, 'README.txt')
        for name in package_interactive.APPS:
            bundle(root, name + '.debug', debug=True)
    else:
        required_file(root, 'Contents/Info.plist')
        binary(root, 'Contents/MacOS/Cavetto', arches)
        try:
            verify_package.verify_desktop_dir(root, 'macos', arches)
        except ExpatError as exc:
            raise ValueError('Invalid Cavetto desktop Info.plist') from exc
        for name in NOTICES:
            required_file(root, 'Contents/Resources/' + name)
    return {'platform': 'macos', 'layout': layout, 'arches': arches, 'status': 'PASS',
            'inspection': 'portable-package-structure', 'signature': 'unchecked',
            'native_execution': 'not-tested', 'embedded_resources': 'not-tested'}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--path', required=True, type=Path)
    parser.add_argument('--layout', required=True, choices=('core', 'interactive', 'app'))
    parser.add_argument('--arches', default='arm64')
    args = parser.parse_args()
    try:
        result = verify(args.path, args.layout, args.arches.split(','))
    except (ValueError, OSError, struct.error) as exc:
        print(f'CAVETTO_MACOS_PACKAGE_REJECTED:{exc}', file=sys.stderr)
        return 1
    print('CAVETTO_MACOS_PACKAGE_VERIFIED:' + json.dumps(result, sort_keys=True))
    return 0


if __name__ == '__main__':
    sys.exit(main())
