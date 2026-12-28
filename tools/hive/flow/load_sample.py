"""Read visible cgroup v2 pressure synchronously. No worker limits or admission decisions."""
import math
import os
from pathlib import Path
import sys


def cgroup_scopes():
    """Visible ancestors, root to leaf. An unknown v2 membership is not a sample."""
    try:
        rows = Path('/proc/self/cgroup').read_text().splitlines()
    except FileNotFoundError:
        return []
    for row in rows:
        if row.startswith('0::'):
            group = Path(row[3:])
            if not group.is_absolute() or '..' in group.parts:
                raise ValueError('invalid cgroup membership')
            scopes = [Path('/sys/fs/cgroup')]
            for part in group.parts[1:]:
                scopes.append(scopes[-1]/part)
            return scopes
    return []


def _count(value):
    if not value.isdecimal():
        raise ValueError('invalid cgroup counter')
    return int(value)


def _stats(path, *keys):
    rows = dict(line.split() for line in path.read_text().splitlines())
    return tuple(_count(rows[key]) for key in keys)


def _memory_limit(scope, root):
    bounds = []
    for key in ('memory.high', 'memory.max'):
        try:
            bounds.append((scope/key).read_text().strip())
        except FileNotFoundError:
            if not root:
                raise
    if len(bounds)==1:
        raise ValueError('incomplete memory limits')
    return min((_count(n) for n in bounds if n!='max'), default=None)


def _available(scope, limit):
    current = _count((scope/'memory.current').read_text().strip())
    file, shared, dirty, writing, idle, active = _stats(
        scope/'memory.stat', 'file', 'shmem', 'file_dirty', 'file_writeback',
        'inactive_file', 'active_file')
    # The file LRUs already exclude tmpfs. Cap their sum separately rather
    # than subtracting shmem twice. Keep half of active pages and all slab.
    cache = max(0, min(file, current) - shared)
    idle = min(idle, cache)
    credit = max(0, idle + min(active, cache-idle)//2 - dirty - writing)
    return max(0, limit - current + credit)


def _snapshot():
    scopes = cgroup_scopes()
    capacity = len(os.sched_getaffinity(0))
    if not scopes or not capacity:
        raise ValueError('missing resource limits')
    limits, usage, events, headroom = [], [], {}, []
    for scope in scopes:
        leaf = scope == scopes[-1]
        # The real hierarchy root can lack controller limit files.
        root = scope == scopes[0] and not leaf
        try:
            quota, period = (scope/'cpu.max').read_text().split()
        except FileNotFoundError:
            if not root:
                raise
            quota, period = 'max', '1'
        period = _count(period)
        if not period:
            raise ValueError('invalid CPU period')
        cores = _count(quota)/period if quota!='max' else None
        if cores is not None:
            if not cores:
                raise ValueError('invalid CPU quota')
            capacity = min(capacity, cores)
        # A finite ancestor also charges siblings. Measure its own usage
        # against its own quota, and apply process affinity at the leaf.
        if leaf:
            cores = capacity
        if cores is not None:
            usage.append((cores, _stats(scope/'cpu.stat', 'usage_usec')[0]))
        bound = _memory_limit(scope, root)
        domain = scope.stat().st_ino
        limits.append((domain, cores, bound))
        if bound is not None:
            headroom.append(_available(scope, bound))
        if leaf or bound is not None:
            events[domain] = _stats(scope/'memory.events', 'high', 'oom', 'oom_kill')
    if not headroom:
        raise ValueError('no visible memory limit')
    return limits, usage, events, min(headroom)


class Sampler:
    """Return a pressure ratio and spare bytes, or None without a comparable interval."""
    def __init__(self):
        self.previous = None

    def read(self, now):
        previous, self.previous = self.previous, None
        if sys.platform!='linux' or type(now) not in (float,int):
            return None
        try:
            if not math.isfinite(now) or (previous and now<=previous[0]):
                return None
            limits, usage, events, available = _snapshot()
            self.previous = now, limits, usage, events
            if not previous:
                return None
            then, old_limits, old_usage, old_events = previous
            for domain in events.keys() & old_events.keys():
                if any(new>old for new,old in zip(events[domain],old_events[domain])):
                    return 1., 0
            if limits!=old_limits or events!=old_events:
                return None
            ratios = [(used-old)/(now-then)/1e6/cores
                      for (cores,used),(_,old) in zip(usage,old_usage)]
            if min(ratios)<0 or not math.isfinite(max(ratios)):
                return None
            return max(ratios), available
        except (OSError, AttributeError, NotImplementedError, ValueError, KeyError, ArithmeticError):
            self.previous = None
            return None
