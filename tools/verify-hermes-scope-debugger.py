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
    parser.add_argument("--sys-dir", required=True, help="Path to staged Hermes sys dir")
    parser.add_argument("--hermesc", default=None, help="Path to hermesc (defaults to <sys-dir>/bin/hermesc)")
    args = parser.parse_args()

    sys_dir = Path(args.sys_dir)

    receipt_path = None
    for candidate in ("cavetto-hermes-receipt.json", "hermes-input-receipt.json"):
        p = sys_dir / candidate
        if p.is_file():
            receipt_path = p
            break
    if receipt_path is None:
        print(f"PREFLIGHT_PENDING: missing cavetto-hermes-receipt.json or hermes-input-receipt.json in {sys_dir}", file=sys.stderr)
        return 2

    receipt = json.loads(receipt_path.read_text())
    hermesc = Path(args.hermesc) if args.hermesc else (sys_dir / (receipt.get("compiler", {}).get("binary") or "bin/hermesc"))
    hermes_lib = sys_dir / (receipt.get("engine", {}).get("binary") or "lib/libhermesvm_a.a")
    if not hermes_lib.is_file():
        raise SystemExit(f"Missing Full Hermes VM archive {hermes_lib}")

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

    build_flags = (receipt.get("build") or {}).get("flags") or []
    debugger_disabled = any(f.lower() in ("-dhermes_enable_debugger=false", "-dhermes_enable_debugger=off") for f in build_flags)

    print(json.dumps({
        "ok": True,
        "sys_dir": str(sys_dir),
        "receipt": str(receipt_path),
        "hermes_lib": str(hermes_lib),
        "receipt_variant": (receipt.get("engine") or {}).get("variant") or receipt.get("variant"),
        "debugger_enabled_flag": not debugger_disabled,
        "verified_symbols": syms,
        "fixture_hbc_sha256_prefix": hbc_sha,
    }, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
