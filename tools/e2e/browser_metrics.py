"""Screen coordinates and process-tree memory sampling for Web Preview e2e.

The browser is the process that owns the wasm heap, so `process_rss_kib` from the
native host driver has no meaning on the Web target. These helpers measure the
whole browser process tree from `/proc`, which is the closest honest analogue,
and are deliberately Linux-only: the Chrome e2e harness itself only runs on
Linux/Xvfb.
"""

from __future__ import annotations

import os
import statistics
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


def process_rss_kib(pid: int) -> int | None:
    """Resident set size of a single process, in KiB. None when the pid is gone."""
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


def _proc_parent_map() -> dict[int, int]:
    parents: dict[int, int] = {}
    for entry in PROC_ROOT.iterdir():
        if not entry.name.isdigit():
            continue
        try:
            for line in (entry / "status").read_text().splitlines():
                if line.startswith("PPid:"):
                    parents[int(entry.name)] = int(line.split()[1])
                    break
        except (OSError, ValueError, IndexError):
            continue
    return parents


def process_tree_pids(root_pid: int) -> list[int]:
    """root_pid followed by all of its descendants."""
    parents = _proc_parent_map()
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
    """Sum of RSS over root_pid and its descendants. None when nothing is alive."""
    total = 0
    alive = 0
    for pid in process_tree_pids(root_pid):
        rss = process_rss_kib(pid)
        if rss is None:
            continue
        total += rss
        alive += 1
    return total if alive else None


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
