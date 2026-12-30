"""Admission evidence in the queue transaction. No labels, paths or lease tokens."""
import hashlib
import json

from capacity import TTL

REASONS = frozenset(('claimed', 'capacity', 'model_capacity', 'provider', 'quota',
                     'dependency', 'writer', 'cooldown', 'width', 'priority'))
VOTES = frozenset(('fixed', 'peer', 'unknown', 'pressure_cpu', 'pressure_memory',
                   'pressure_process', 'provider', 'hold', 'idle', 'missing',
                   'grow', 'sampling', 'resume'))


def install(c):
    # Keep the existing votes, leases and event stream writable by old clients.
    c.execute("""CREATE TABLE IF NOT EXISTS flow_admission(
        slot TEXT, batch TEXT, attempt INTEGER, reason TEXT, vote TEXT,
        first_at REAL, at REAL, active INTEGER, target INTEGER, models INTEGER, model_cap INTEGER,
        PRIMARY KEY(slot,batch,attempt,reason,vote)) WITHOUT ROWID""")


def digest(key):
    return hashlib.sha256(key.encode()).hexdigest()


def batch_id(jobs):
    # Ordinary Pool jobs need not have a Flow run. Group by the actual roster.
    return digest(json.dumps(sorted(jobs))) if jobs else None


def provider_gate(window):
    return 'quota' if window.get('cause') in ('429', 'credit') else 'provider'


def vote_of(controller):
    """The foreground's own vote, independent of other live ceilings."""
    if controller is None:
        return 'fixed'
    if not controller.started:
        return 'unknown'
    if controller.vote:
        at, reason = controller.vote
        if reason in VOTES and 0 <= controller.clock() - at < TTL:
            return reason
    return 'unknown'


def record(c, now, entries, controller, active, target, models, model_cap, *, following=False):
    """One sample per reason and vote, refreshed at most every half TTL on a steady wait."""
    if not entries:
        return
    vote = 'peer' if following else vote_of(controller)
    # A fresh claim always replaces an earlier claim, e.g. a withdrawn attempt.
    # Multiple polls do not create unbounded rows or imply uninterrupted waits.
    c.executemany("""INSERT INTO flow_admission VALUES(?,?,?,?,?,?,?,?,?,?,?)
        ON CONFLICT(slot,batch,attempt,reason,vote) DO UPDATE SET
          at=excluded.at, active=excluded.active, target=excluded.target,
          models=excluded.models, model_cap=excluded.model_cap
        WHERE excluded.reason='claimed' OR excluded.at < at OR excluded.at-at>=?
           OR target<>excluded.target OR model_cap<>excluded.model_cap
           OR EXISTS (SELECT 1 FROM flow_admission a
                      WHERE a.slot=excluded.slot AND a.batch=excluded.batch AND a.attempt=excluded.attempt
                        AND a.at>flow_admission.at)""",
        ((digest(key), batch or '', attempt, reason, vote, now, now, active, target, models, model_cap, TTL / 2)
         for key, (batch, attempt, reason) in entries.items() if reason in REASONS))
