#!/usr/bin/env python3
"""Check exact export selection against the native Foundation Host and Dev CLI."""
import argparse
from functools import partial
import hashlib
import importlib
import os
from pathlib import Path
import subprocess
import tempfile

from dev_credentials import control_env

foundation = importlib.import_module("run-foundation-cli")
LITERAL = "Imports/读书,笔记.txt"
LEFT, RIGHT = LITERAL.split(",")
OTHER = "Imports/second.txt"
FILES = {
    LITERAL: "第一行,读书\r\n笔记\n".encode(),
    LEFT: b"left",
    RIGHT: b"right",
    OTHER: b"second\x00file",
}


def reject_export(cli, ready, dest, args, code, reason):
    result = subprocess.run(
        [cli, "--ready-file", ready, "storage", "export", "--dest", dest, *args],
        capture_output=True, text=True, timeout=10, env=control_env())
    assert result.returncode == code and not result.stdout and reason in result.stderr, args


def invalid_options(cli, root):
    # A missing descriptor distinguishes argument errors from an attempted RPC.
    for args, code, reason in [
        (["--path"], 2, "a value is required"),
        (["--path", LITERAL, "--paths", OTHER], 2, "cannot be used with"),
        (["--paths", OTHER, "--path", LITERAL], 2, "cannot be used with"),
        (["--path", ""], 1, "valid paths"),
        (["--path", LITERAL, "--path", "  "], 1, "valid paths"),
        (["--paths", "file,"], 1, "valid paths"),
        (["--paths", "one,one"], 1, "duplicate Cavetto Home file path"),
        (["--path", LITERAL, "--path", "../outside"], 1, "expected a relative Cavetto Home file path"),
    ]:
        reject_export(cli, root / "missing", root, args, code, reason)
    print("PASS rejected invalid selections before RPC", flush=True)


def exercise(root, executable, ready, *, host, cli, storage, **_):
    def check(label, args, expected):
        dest = root / label
        dest.mkdir()
        receipt = cli("storage", "export", "--dest", dest, *args)
        assert receipt["verified"] is True
        assert receipt["total_bytes"] == sum(len(FILES[path]) for path in expected)
        assert receipt["exported_files"] == [
            {"relative_path": path, "bytes": len(FILES[path]), "sha256": hashlib.sha256(FILES[path]).hexdigest()}
            for path in expected
        ]
        assert {p.relative_to(dest).as_posix(): p.read_bytes() for p in dest.rglob("*") if p.is_file()} == {
            path: FILES[path] for path in expected
        }
        print("PASS", label, expected, flush=True)

    with host():
        (storage / "Imports").mkdir(mode=0o700, exist_ok=True)
        for path, data in FILES.items():
            (storage / path).write_bytes(data)
        check("literal", ["--path", LITERAL], [LITERAL])
        check("parallel", ["--path", OTHER, "--path", LITERAL], [OTHER, LITERAL])
        # Both halves exist. The old list must never guess the literal file.
        check("legacy", ["--paths", LITERAL], [LEFT, RIGHT])
        check("all", [], sorted(FILES))
        dest = root / "invalid"
        dest.mkdir()
        assert ready.is_file()
        reject_export(executable, ready, dest, ["--path", LITERAL, "--path", "../outside"],
                      1, "expected a relative Cavetto Home file path")
        assert not list(dest.iterdir())
        assert all((storage / name).read_bytes() == data for name, data in FILES.items())
        print("PASS CLI rejected mixed selection without partial export")


def main():
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/debug/cavetto-dev")
    parser.add_argument("--host", default="target/debug/cavetto-dev-host")
    parser.add_argument("--out", required=True, type=Path)
    parser.set_defaults(feed=Path("apps/foundation/welcome.xml"), profile="release", signed=False,
                        android_serial=None, ios_udid=None, width=880, height=680)
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        invalid_options(args.cli, root)
        env = dict(os.environ, XDG_RUNTIME_DIR=str(root))
        profile = root / "profile"
        driver = partial(exercise, root, args.cli, profile / "ready.json")
        foundation.verify(args, env, profile, driver=driver)


if __name__ == "__main__":
    main()
