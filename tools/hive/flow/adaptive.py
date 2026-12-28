"""Measured headroom for opt-in automatic foregrounds sharing one job database."""
from collections import Counter
import math
import time
import uuid

from capacity import LIMIT, ADAPTIVE_MAX

INTERVAL = 3
TTL = 4 * INTERVAL
RESERVE = 1024 << 20
PER_SLOT = 96 << 20


def current(c, now):
    """Ignore abandoned controllers. Use the most conservative live target."""
    if not c.execute("SELECT 1 FROM sqlite_master WHERE name='flow_capacity' AND type='table'").fetchone():
        return LIMIT
    row = c.execute("SELECT min(target) FROM flow_capacity WHERE expires>? AND expires<=?",
                    (now, now + TTL)).fetchone()
    target = row[0]
    return target if type(target) is int and LIMIT <= target <= ADAPTIVE_MAX else LIMIT


class Admission:
    def __init__(self, sampler=None, *, clock=time.monotonic):
        if sampler is None:
            from load_sample import Sampler
            sampler = Sampler()
        self.sampler = sampler
        self.clock = clock
        self.owner = uuid.uuid4().hex
        self.last = None
        self.pending = False
        self.sample = None
        self.stable = 0
        self.target = self.applied = self.peak = LIMIT
        self.reasons = Counter()
        self.samples = 0
        self.started = False

    def poll(self):
        # No filesystem reads while holding the SQLite write lock.
        now = self.clock()
        if self.last is not None and 0 <= now - self.last < INTERVAL:
            return
        stale = self.last is None or not 0 <= now - self.last < TTL
        self.last = now
        self.pending = True
        sample = self.sampler.read(now)
        self.samples += 1
        self.sample = None if stale else sample

    def _next(self, active, models, waiting):
        stable, self.stable = self.stable, 0
        if self.sample is None:
            return LIMIT, 'missing'
        cpu, available = self.sample
        if not math.isfinite(cpu) or cpu < 0 or type(available) is not int or available < 0:
            return LIMIT, 'missing'
        if cpu >= .90 or available < RESERVE:
            return LIMIT, 'pressure'
        if active < self.applied - 1 or models < max(1, self.applied - 4):
            return max(LIMIT, self.applied - 4), 'idle'
        increase = min(4, (available - RESERVE) // PER_SLOT, ADAPTIVE_MAX - self.applied)
        if not waiting or cpu > .70 or increase <= 0:
            return self.applied, 'hold'
        if self.target > self.applied:
            # Keep a healthy vote while a second controller completes its own sample pair.
            return min(self.target, self.applied + increase), 'hold'
        if not stable:
            self.stable = 1
            return self.applied, 'sampling'
        return self.applied + increase, 'grow'

    def decide(self, c, now, active, models, windows, waiting):
        # Rate-limit probes and recovery ramps take precedence over spare CPU.
        paused = any(w.get('failures') or w['until'] > now or
                     (w.get('recovered_at') and now - w['recovered_at'] < 60)
                     for w in windows)
        expired = self.last is None or not 0 <= self.clock() - self.last < TTL
        if self.pending or (paused or expired) and self.target != LIMIT:
            # A peer may have finished the same increase since our last transaction.
            self.applied = min(self.target, current(c, now))
            if paused or expired:
                self.stable = 0
                self.target, reason = LIMIT, 'provider' if paused else 'missing'
            else:
                self.target, reason = self._next(active, models, waiting)
            self.pending = False
            self.reasons[reason] += 1
            self.started = True
            c.execute("DELETE FROM flow_capacity WHERE expires<=? OR expires>?", (now, now + TTL))
            c.execute("INSERT OR REPLACE INTO flow_capacity VALUES(?,?,?)", (self.owner, self.target, now + TTL))
        self.applied = min(self.target, current(c, now))
        self.peak = max(self.peak, self.applied)
        return self.applied

    def close(self, pool):
        if self.started:
            with pool.transaction() as c:
                c.execute("DELETE FROM flow_capacity WHERE owner=?", (self.owner,))
            self.started = self.pending = False
            self.stable = 0
            self.last = None
            self.target = LIMIT

    def summary(self):
        return dict(base=LIMIT, maximum=ADAPTIVE_MAX, target=self.applied, peak_target=self.peak,
                    samples=self.samples, decisions=sum(self.reasons.values()), reasons=dict(self.reasons))
