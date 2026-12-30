"""Screen coordinates and process-tree memory sampling for Web Preview e2e.

The browser is the process that owns the wasm heap, so `process_rss_kib` from the
native host driver has no meaning on the Web target. These helpers measure the
whole browser process tree from Linux `/proc` or macOS `ps`. The Chrome
window harness still requires Linux/Xvfb.
"""

from __future__ import annotations

import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

PROC_ROOT = Path("/proc")


def canvas_origin(geometry):
    """Return the app canvas origin in X11 screen pixels at the harness's 1× scale."""
    frame = max(0.0, float(geometry["outerHeight"]) - float(geometry["innerHeight"]))
    return (float(geometry["screenX"]) + float(geometry["canvasLeft"]),
            float(geometry["screenY"]) + frame + float(geometry["canvasTop"]))


def _page_size_kib() -> int:
    return os.sysconf("SC_PAGE_SIZE") // 1024


def _darwin_sample() -> dict[int, tuple[int, int]]:
    """Map a PID to its parent and RSS in KiB without reading command lines."""
    try:
        rows = subprocess.check_output(
            ["/bin/ps", "-axo", "pid=,ppid=,rss="], text=True, timeout=5
        )
    except (OSError, subprocess.SubprocessError):
        return {}
    values = {}
    for row in rows.splitlines():
        fields = row.split()
        if len(fields) == 3 and all(field.isdecimal() for field in fields):
            pid, parent, rss = map(int, fields)
            values[pid] = parent, rss
    return values


def process_rss_kib(pid: int) -> int | None:
    """Resident set size of a single process, in KiB. None when the pid is gone."""
    if sys.platform == "darwin":
        row = _darwin_sample().get(pid)
        return row[1] if row else None
    try:
        fields = (PROC_ROOT / str(pid) / "statm").read_text().split()
    except OSError:
        return None
    if len(fields) < 2:
        return None
    try:
        return int(fields[1]) * _page_size_kib()
    except ValueError:
        return None


def _proc_identity(pid: int) -> tuple[int, int] | None:
    """Live parent PID and start ticks. The stat command name can contain ')'."""
    try:
        stat = (PROC_ROOT / str(pid) / "stat").read_bytes()
        _, sep, tail = stat.rpartition(b")")
        fields = tail.split()  # state is field 3, parent is 4, start time is 22.
        if not sep or fields[0] in (b"Z", b"X", b"x"):
            return None
        return int(fields[1]), int(fields[19])
    except (OSError, ValueError, IndexError):
        return None


def _proc_snapshot() -> dict[int, tuple[int, int]]:
    sample = {}
    try:
        for entry in PROC_ROOT.iterdir():
            if entry.name.isdigit():
                pid = int(entry.name)
                identity = _proc_identity(pid)
                if identity is not None:
                    sample[pid] = identity
    except OSError:
        return {}
    return sample


def process_tree_pids(root_pid: int) -> list[int]:
    """root_pid followed by all of its descendants."""
    if sys.platform == "darwin":
        return _tree(root_pid, {pid: row[0] for pid, row in _darwin_sample().items()})
    return _tree(root_pid, {pid: row[0] for pid, row in _proc_snapshot().items()})


def _tree(root_pid: int, parents: dict[int, int]) -> list[int]:
    children: dict[int, list[int]] = {}
    for pid, ppid in parents.items():
        children.setdefault(ppid, []).append(pid)
    out: list[int] = []
    seen: set[int] = set()
    stack = [root_pid]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        out.append(pid)
        stack.extend(children.get(pid, []))
    return out


def process_tree_rss_kib(root_pid: int) -> int | None:
    """Sum a live process tree. Discard incomplete samples and changed identities."""
    if sys.platform == "darwin":
        sample = _darwin_sample()
        if root_pid not in sample:
            return None
        pids = _tree(root_pid, {pid: row[0] for pid, row in sample.items()})
        return sum(sample[pid][1] for pid in pids)
    sample = _proc_snapshot()
    if root_pid not in sample:
        return None
    pids = _tree(root_pid, {pid: row[0] for pid, row in sample.items()})
    total = 0
    for pid in pids:
        rss = process_rss_kib(pid)
        if rss is None:
            return None
        total += rss
    # Recheck the root last, including when an orphan still reports RSS.
    if any(_proc_identity(pid) != sample[pid] for pid in reversed(pids)):
        return None
    return total


def median_tree_rss_kib(root_pid: int, samples: int = 3, interval_s: float = 0.2) -> int | None:
    """Median tree RSS across a few samples, to damp GC and allocator jitter."""
    values: list[int] = []
    for i in range(max(1, samples)):
        if i:
            time.sleep(interval_s)
        rss = process_tree_rss_kib(root_pid)
        if rss is not None:
            values.append(rss)
    if not values:
        return None
    return int(statistics.median(values))
