#!/usr/bin/env python3
"""D0 Preflight Check: Verify Hermes debug artifacts, receipt, symbols, and hermesc -Og -Xg3."""

import argparse
import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path


def check_nm_symbols(lib_path: Path) -> list[str]:
    out = subprocess.check_output(["nm", "-C", "--defined-only", str(lib_path)], text=True, errors="replace")
    required = [
        "HermesRuntimeImpl::getDebugger",
        "Debugger::",
        "AsyncDebuggerAPI",
        "ProgramState",
    ]
    found = []
    for sym in required:
        if sym in out:
            found.append(sym)
        else:
            raise AssertionError(f"Missing Hermes debugger symbol '{sym}' in {lib_path}")
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify D0 Hermes Scope Debugger preflight prerequisites")
    parser.add_argument("--sys-dir", default="linux/Frameworks-vanilla", help="Path to staged Hermes sys dir")
    parser.add_argument("--hermesc", default="tools/hermes-vanilla/hermesc-linux-x64", help="Path to hermesc")
    args = parser.parse_args()

    sys_dir = Path(args.sys_dir)
    hermesc = Path(args.hermesc)

    receipt_path = sys_dir / "hermes-input-receipt.json"
    if not receipt_path.exists():
        print(f"PREFLIGHT_PENDING: missing {receipt_path}", file=sys.stderr)
        return 2

    receipt = json.loads(receipt_path.read_text())
    lib_candidates = (
        list(sys_dir.glob("lib/*.a"))
        + list(sys_dir.glob("lib/*.so"))
        + list(sys_dir.glob("linux-static/*.a"))
    )
    if not lib_candidates:
        raise SystemExit(f"No Hermes library found under {sys_dir / 'lib'} or {sys_dir / 'linux-static'}")

    hermes_lib = None
    for preferred in (
        sys_dir / "lib" / "libhermesvm_a.a",
        sys_dir / "linux-static" / "libhermesvm_a.a",
        sys_dir / "lib" / "libhermesvmlean_a.a",
        sys_dir / "linux-static" / "libhermesvmlean_a.a",
        sys_dir / "lib" / "libhermesvm_lean.a",
    ):
        if preferred.exists():
            hermes_lib = preferred
            break
    if hermes_lib is None:
        hermes_lib = lib_candidates[0]

    syms = check_nm_symbols(hermes_lib)
    if not hermesc.exists():
        raise SystemExit(f"Missing matching compiler {hermesc}")

    fixture = Path("tests/fixtures/scope-probe.js")
    if not fixture.exists():
        raise SystemExit(f"Missing D0 fixture {fixture}")

    with tempfile.TemporaryDirectory() as td:
        hbc = Path(td) / "scope-probe.hbc"
        subprocess.check_call([str(hermesc), "-Xes6-block-scoping", "-Og", "-Xg3", "-emit-binary", "-out", str(hbc), str(fixture)])
        hbc_sha = hashlib.sha256(hbc.read_bytes()).hexdigest()[:16]

    print(json.dumps({
        "ok": True,
        "sys_dir": str(sys_dir),
        "hermes_lib": str(hermes_lib),
        "receipt_variant": receipt.get("variant"),
        "debugger_enabled_flag": receipt.get("enable_debugger", True),
        "verified_symbols": syms,
        "fixture_hbc_sha256_prefix": hbc_sha,
    }, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
