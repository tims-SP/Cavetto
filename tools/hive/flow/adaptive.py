"""Measured headroom for automatic foregrounds sharing one job database."""
from collections import Counter
import math
import time
import uuid

from capacity import LIMIT, ADAPTIVE_MAX, INTERVAL, TTL, current, executor_size

RESERVE = 1024 << 20
PER_SLOT = 96 << 20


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
        self.width = executor_size()
        self.target = self.applied = LIMIT
        self.ceiling = self.model_ceiling = self.peak = 0
        self.reasons = Counter()
        self.vote_seconds = Counter()
        self.vote = None
        self.wait_at_capacity = 0.0
        self.wait = None
        self.samples = 0
        self.started = False

    def _finish_vote(self, now):
        if self.vote is not None:
            start, cause = self.vote
            self.vote_seconds[cause] += max(0, min(now - start, TTL))
            self.vote = None

    def observe_wait(self, blocked, lifetime, *, voted=True):
        """Measure a local runnable backlog only while its observation is fresh."""
        # Reuse the decision instant. A Pool following a peer might never vote.
        if not voted:
            self.observed_at = self.clock()
        now = self.observed_at
        if self.wait is not None:
            start, expiry = self.wait
            self.wait_at_capacity += max(0, min(now, expiry) - start)
        self.wait = (now, now + lifetime) if blocked else None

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

    def _headroom(self, active, models):
        # Memory and process room include already occupied slots. Only the
        # remaining headroom may be spent, even on the first CPU interval.
        cpu, available = self.sample if self.sample is not None else (
            None, getattr(self.sampler, 'available', None))
        bound = getattr(self.sampler, 'memory_limit', None)
        reserve = RESERVE if bound is None else min(RESERVE, bound // 4)
        room = getattr(self.sampler, 'process_room', None)
        ceiling = self.width
        # Pin the model budget to the same sample as the total. A completed
        # local task cannot be exchanged for an unsampled model slot.
        model_ceiling = self.width
        if room is not None:
            ceiling = min(ceiling, active + room if room else 0)
            model_ceiling = min(model_ceiling, models + room)
        if type(available) is int and available >= 0:
            free = (available - reserve) // PER_SLOT
            ceiling = min(ceiling, max(0, active + free))
            model_ceiling = min(model_ceiling, models + max(0, free))
            if available < reserve:
                # More than one foreground can drain at once. An OOM or
                # exhausted reserve must never create replacement demand.
                ceiling = min(ceiling, self.applied * available // reserve)
        self.resource = ('process' if room is not None and ceiling == (active + room if room else 0)
                         else 'memory')
        self.ceiling = ceiling
        self.model_ceiling = model_ceiling
        return cpu, available

    def _next(self, active, models, waiting):
        stable, self.stable = self.stable, 0
        cpu, available = self._headroom(active, models)
        ceiling = self.ceiling
        if ceiling < self.applied:
            return ceiling, 'pressure'
        if self.applied == 0:
            # Recover a single seat even with a busy CPU. Without this,
            # a paused provider could never admit its first recovery probe.
            return (1, 'resume') if ceiling else (0, 'pressure')
        if (cpu is None or not math.isfinite(cpu) or cpu < 0 or
                type(available) is not int or available < 0):
            return min(ceiling, LIMIT), 'missing'
        if cpu >= .90:
            # Estimate from the jobs still running. A lower vote from another
            # controller (or our last poll) has not yet drained those leases.
            basis = max(active, self.target)
            return min(self.applied, max(1, int(basis * .80 / cpu))), 'pressure'
        # Three busy compiler cores on a four-core host can hold CPU near
        # 75% long after a burst. Recover a single model seat at a time,
        # only below the load target and only if all existing seats are busy.
        if (.70 < cpu < .80 and waiting and active == models == self.applied
                and self.applied == self.target < LIMIT and ceiling > self.applied):
            candidate = self.applied + 1
        elif cpu > .70 or ceiling == self.applied:
            # A peer's lower vote still gates all claims. Don't turn it
            # into our own permanent cut while the CPU is in the hold band.
            keep = min(self.target, max(LIMIT, self.applied))
            return min(keep, ceiling), 'hold'
        elif self.applied < LIMIT:
            # Restore the starting budget as soon as resources recover,
            # including when there was no room for even one process.
            candidate = min(LIMIT, ceiling)
        else:
            if active < self.applied - 1 or models < max(1, self.applied - 4):
                return max(LIMIT, self.applied - max(1, self.applied // 4)), 'idle'
            if not waiting:
                return self.applied, 'hold'
            # Grow proportionally, slowing as the CPU approaches its target.
            step = max(1, int(self.applied * min(.25, .80 - cpu)))
            candidate = min(self.applied + step, ceiling)
        # Compare our vote to the proposed step. A smaller rise voted
        # earlier must not reset the two-sample window indefinitely.
        if self.target >= candidate:
            return candidate, 'hold'
        if not stable:
            self.stable = 1
            return self.target, 'sampling'
        return candidate, 'grow'

    def decide(self, c, now, active, models, windows, waiting):
        # Rate-limit probes and recovery ramps take precedence over spare CPU.
        paused = any(w.get('failures') or w['until'] > now or
                     (w.get('recovered_at') and now - w['recovered_at'] < 60)
                     for w in windows)
        self.observed_at = self.clock()
        expired = self.last is None or not 0 <= self.observed_at - self.last < TTL
        if self.pending or (paused or expired) and self.target > LIMIT:
            # A peer may have finished the same increase since our last transaction.
            self.applied = min(self.target, current(c, now))
            if expired or not self.pending:
                self.stable = 0
                # A delayed transaction loses its growth signal, never a
                # known memory or process constraint from the pending poll.
                if self.pending:
                    self._headroom(active, models)
                self.target = min(self.applied, LIMIT, self.ceiling)
                reason = 'pressure' if self.ceiling < min(self.applied, LIMIT) else 'missing'
            else:
                self.target, reason = self._next(active, models, waiting and not paused)
            if paused:
                # Only the provider gate can admit the recovery probe.
                # Local jobs must still be able to refill a recovered budget.
                if self.applied >= LIMIT:
                    self.stable = 0
                # Local leases also obey a tighter resource vote while the
                # model service is recovering. Keep that pressure visible.
                if reason != 'pressure' or self.target > LIMIT:
                    reason = 'provider'
                self.target = min(self.target, LIMIT)
            self.pending = False
            self.reasons[reason] += 1
            self._finish_vote(self.observed_at)
            cause = reason
            if reason == 'pressure':
                constrained = self.ceiling == 0 or self.ceiling < self.applied
                cause = 'pressure_' + (self.resource if constrained else 'cpu')
            elif self.target == self.ceiling < LIMIT:
                # Repeated samples can hold an already reduced ceiling while
                # the provider is paused. It still binds local work.
                cause = 'pressure_' + self.resource
            self.vote = self.observed_at, cause
            self.started = True
            c.execute("DELETE FROM flow_capacity WHERE expires<=? OR expires>?", (now, now + TTL))
            # Keep the three-column vote writable by existing controllers.
            # The model constraint follows its owner's expiry in this transaction.
            c.execute("INSERT OR REPLACE INTO flow_capacity(owner,target,expires) VALUES(?,?,?)",
                      (self.owner, self.target, now + TTL))
            c.execute("INSERT OR REPLACE INTO flow_model_limit(owner,slots) VALUES(?,?)",
                      (self.owner, self.model_ceiling))
        self.applied = min(self.target, current(c, now))
        self.peak = max(self.peak, self.applied)
        return self.applied

    def close(self, pool):
        if self.started:
            with pool.transaction() as c:
                c.execute("DELETE FROM flow_capacity WHERE owner=?", (self.owner,))
            self.observed_at = self.clock()
            self._finish_vote(self.observed_at)
            self.observe_wait(False, 0)
            self.started = self.pending = False
            self.stable = 0
            self.last = None
            self.target = LIMIT
        elif self.wait is not None:
            self.observe_wait(False, 0, voted=False)

    def summary(self):
        return dict(base=LIMIT, maximum=ADAPTIVE_MAX, target=self.applied, peak_target=self.peak,
                    resource_limit=self.ceiling, samples=self.samples, decisions=sum(self.reasons.values()),
                    reasons=dict(self.reasons), vote_seconds={k: round(v, 3) for k, v in self.vote_seconds.items()},
                    wait_at_capacity_seconds=round(self.wait_at_capacity, 3))
