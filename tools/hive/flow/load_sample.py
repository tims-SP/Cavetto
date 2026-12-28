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
    missing = 0
    complete = True
    for key in ('memory.high', 'memory.max'):
        try:
            raw = (scope/key).read_text().strip()
            if raw != 'max':
                bounds.append(_count(raw))
        except FileNotFoundError:
            missing += 1
        except _ERRORS:
            complete = False
    # A hierarchy root may omit the entire controller. A single valid
    # bound still constrains admission even when we cannot infer spare CPU.
    intact = complete and (not missing or (root and missing == 2))
    return min(bounds, default=None), intact


def _available(scope, limit):
    current = _count((scope/'memory.current').read_text().strip())
    try:
        file, shared, dirty, writing, idle, active = _stats(
            scope/'memory.stat', 'file', 'shmem', 'file_dirty', 'file_writeback',
            'inactive_file', 'active_file')
    except _ERRORS:
        # No cache credit on incomplete statistics. Keep the hard bound.
        return max(0, limit - current), False
    # The file LRUs already exclude tmpfs. Cap their sum separately rather
    # than subtracting shmem twice. Keep half of active pages and all slab.
    cache = max(0, min(file, current) - shared)
    idle = min(idle, cache)
    credit = max(0, idle + min(active, cache-idle)//2 - dirty - writing)
    return max(0, limit - current + credit), True


_ERRORS = (OSError, AttributeError, NotImplementedError, ValueError, KeyError, ArithmeticError)


def _pressure(scope, prior):
    # Retain each missing baseline separately. A damaged high row must
    # neither hide a new OOM nor permit growth from an incomplete sample.
    try:
        lines = (scope/'memory.events').read_text().splitlines()
    except _ERRORS:
        return prior, False, False
    keys = ('high', 'oom', 'oom_kill')
    counts = {}
    intact = True
    for line in lines:
        row = line.split()
        if len(row) != 2:
            intact = False
            continue
        key, raw = row
        if key in keys:
            try:
                counts[key] = _count(raw)
            except ValueError:
                intact = False
    increased = any(counts[k] > prior[k] for k in counts.keys() & prior.keys())
    return prior | counts, intact and len(counts) == len(keys), increased


def _descriptor_room():
    import resource
    soft, _ = resource.getrlimit(resource.RLIMIT_NOFILE)
    if soft == resource.RLIM_INFINITY:
        soft = os.sysconf("SC_OPEN_MAX")
    return max(0, (soft - len(os.listdir('/proc/self/fd')) - 32) // 8)


# pids.current includes threads. Observed up to 35 in a CLI child;
# budget additional tasks for supervision and brief startup bursts.
TASKS_PER_SLOT = 48


def _tasks_left(scope, root):
    try:
        bound = (scope/'pids.max').read_text().strip()
    except FileNotFoundError:
        # An absent controller imposes no additional domain-specific limit.
        if not root and (scope/'pids.current').exists():
            raise
        return None
    if bound == 'max':
        return None
    return _count(bound) - _count((scope/'pids.current').read_text().strip())


def _cpu(scopes):
    capacity = len(os.sched_getaffinity(0))
    if not scopes or not capacity:
        raise ValueError('missing resource limits')
    usage = []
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
    return usage


class Sampler:
    """Preserve each known constraint even if a different resource is unreadable."""
    def __init__(self):
        self.previous = None
        self.events = {}
        self.idle_cores = 0.
        self.process_room = self.available = self.memory_limit = None

    def _bounds(self, scopes):
        complete = bool(scopes)
        rooms, memory, limits, events = [], [], [], {}
        pressured = False
        try:
            rooms.append(_descriptor_room())
        except _ERRORS:
            complete = False
        for scope in scopes:
            root = scope == scopes[0] and scope != scopes[-1]
            try:
                tasks = _tasks_left(scope, root)
                if tasks is not None:
                    rooms.append(max(0, (tasks - 32) // TASKS_PER_SLOT))
            except _ERRORS:
                complete = False
            try:
                domain = scope.stat().st_ino
            except _ERRORS:
                complete = False
                continue
            try:
                bound, intact = _memory_limit(scope, root)
                complete = complete and intact
                limits.append((domain, bound))
                if bound is not None:
                    free, measured = _available(scope, bound)
                    memory.append(free)
                    complete = complete and measured
                elif root and intact:
                    continue
            except _ERRORS:
                complete = False
            # Pressure counters are independent of quota and cache data.
            # Keep only baselines for domains still in this hierarchy.
            events[domain], intact, increased = _pressure(scope, self.events.get(domain, {}))
            complete = complete and intact
            pressured = pressured or increased
        self.process_room = min(rooms, default=None)
        self.available = min(memory, default=None)
        self.memory_limit = min((b for _, b in limits if b is not None), default=None)
        self.events = events
        if pressured:
            self.available = 0
        return limits if complete and memory else None, pressured

    def read(self, now):
        previous, self.previous = self.previous, None
        self.idle_cores = 0.
        self.process_room = self.available = self.memory_limit = None
        if sys.platform!='linux' or type(now) not in (float,int):
            return None
        try:
            if not math.isfinite(now) or (previous and now<=previous[0]):
                return None
            try:
                scopes = cgroup_scopes()
            except _ERRORS:
                scopes = []
            limits, pressured = self._bounds(scopes)
            if limits is None:
                return (1., 0) if pressured else None
            try:
                usage = _cpu(scopes)
            except _ERRORS:
                return (1., 0) if pressured else None
            self.previous = now, limits, usage
            if pressured:
                return 1., 0
            if not previous:
                return None
            then, old_limits, old_usage = previous
            if limits!=old_limits or [n for n,_ in usage]!=[n for n,_ in old_usage]:
                return None
            ratios = [(used-old)/(now-then)/1e6/cores
                      for (cores,used),(_,old) in zip(usage,old_usage)]
            if min(ratios)<0 or not math.isfinite(max(ratios)):
                return None
            # Capacity and load can be limited by different ancestors.
            self.idle_cores = max(0., min(cores * (1. - ratio)
                                         for (cores, _), ratio in zip(usage, ratios)))
            return max(ratios), self.available
        except _ERRORS:
            self.previous = None
            return None
