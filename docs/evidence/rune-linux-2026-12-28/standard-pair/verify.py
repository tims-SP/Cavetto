"""Recheck local SDK measurements and distinguish missing inputs from a clean CI run."""
from copy import deepcopy
import hashlib
from pathlib import Path
import runpy


HERE = Path(__file__).resolve().parent
TOOLS = HERE.parents[3] / "tools"


def require(ok, label):
    if not ok:
        raise ValueError(label)


def verify():
    raw = HERE / "measurements"
    sums = {name: digest for digest, name in (
        line.split("  ") for line in (HERE / "SHA256SUMS").read_text().splitlines()
    )}
    measured = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in raw.glob("*.json")}
    require(len(sums) == 7 and measured == sums, "missing or changed measurement")
    gate = runpy.run_path(str(TOOLS / "collect_standard_baseline.py"))
    platforms = ["linux", "web"]

    def collect(strict):
        return gate["collect"](raw, None, None, platforms, "local", "local", ci_gate=strict)

    doc = collect(False)
    require(doc["comparison_status"] == "unverified" and doc["source_matched"] is False,
            "local run promoted to a CI result")
    require(not doc["violations"] and not doc["unsupported"], "unsupported or invalid targets")
    cells = sorted(doc["cells"], key=gate["cell_key"])
    require(len(cells) == 6 and doc["parity"]["uikit_components"] == 81, "coverage")
    gate["validate_targets"](cells, platforms, ci_gate=True)
    try:
        collect(True)
    except ValueError as error:
        require(str(error) == "Expected the full CI commit SHA and numeric run ID", "unexpected CI rejection")
    else:
        raise ValueError("accepted local data for CI")

    def reject(rows):
        try:
            gate["validate_targets"](rows, platforms, ci_gate=True)
        except ValueError:
            return 1
        raise ValueError("accepted incomplete evidence")

    tests = 0
    steps = {}
    for i, cell in enumerate(cells):
        tests += reject(cells[:i] + cells[i + 1:])
        target = cell["platform"]
        benchmark = cell["host_benchmark"]
        require(benchmark["dropped_or_overwritten"] == 0, "lost update")
        steps[target] = steps.get(target, 0) + benchmark["steps"]
        if cell["framework"] == "solid" and cell["mode"] == "full":
            replay = cell["scenario_replay"]
            require(replay["replays"] == {"linux": 20, "web": 5}[target]
                    and replay["events_recorded"] == 100, "replay")
        if target != "web":
            continue
        for key in ("wasm_rune_web", "spidermonkey_worker"):
            for value in (False, 1, "true", None):
                changed = deepcopy(cells)
                if value is None:
                    del changed[i][key]
                else:
                    changed[i][key] = value
                tests += reject(changed)
        changed = deepcopy(cells)
        changed[i]["os_smoke"]["browser_db5_backend"] = "native_sqlite_wal"
        tests += reject(changed)
        if cell["framework"] == "solid":
            for key in ("db5_reload_persisted", "fetch_gateway_verified"):
                for nested in (True, False):
                    changed = deepcopy(cells)
                    row = changed[i]["os_smoke"] if nested else changed[i]
                    row[key] = False
                    tests += reject(changed)
    require(tests == 37 and steps == {"linux": 70, "web": 30}, "missing controls or actions")
    print("Linux/Web local evidence: 6 targets, 81 components, 100 steps, 37 rejections, CI unavailable")


if __name__ == "__main__":
    verify()
