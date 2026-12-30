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


def rebind(c, key, batch, attempt, now):
    """A different ordinary roster must not inherit an earlier live wait."""
    slot = digest(key)
    previous = c.execute("""SELECT batch FROM flow_admission WHERE slot=? AND attempt=?
                            AND at>? ORDER BY at DESC LIMIT 1""", (slot, attempt, now - TTL)).fetchone()
    if previous and previous[0] != batch:
        # This is a boundary only. Do not manufacture a capacity sample.
        c.execute("""INSERT OR REPLACE INTO flow_admission(slot,batch,attempt,reason,vote,at)
                     VALUES(?,?,?,'roster','unknown',?)""", (slot, batch, attempt, now))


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
        if reason in VOTES and 0 <= controller.observed_at - at < TTL:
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


def public(sample):
    """Whitelist the same bounded values for status and offline board exports."""
    if not isinstance(sample, dict):
        return None
    reason, vote = sample.get('reason'), sample.get('vote')
    if type(reason) is not str or reason not in REASONS or type(vote) is not str or vote not in VOTES:
        return None
    times = {k: sample.get(k) for k in ('at', 'first_at')}
    if not all(type(n) in (int, float) and 0 <= n <= 8640000000000 for n in times.values()):
        return None
    counts = {k: sample.get(k) for k in ('target', 'active', 'models', 'model_cap', 'attempt')}
    if not all(type(n) is int and 0 <= n < 2**53 for n in counts.values()) or not counts['attempt']:
        return None
    return dict(reason=reason, vote=vote, **times, **counts)


def current_wait(node, now):
    if node.get('state') != 'ready':
        return None
    if node.get('wait'):
        return 'dependency'
    latest = public(node.get('admission'))
    if (latest and latest['reason'] != 'claimed' and type(node.get('attempt')) is int
            and latest['attempt'] == node['attempt'] + 1
            and type(now) in (float, int) and 0 <= now - latest['at'] < TTL):
        # The graph can resolve a dependency between two admission polls.
        if latest['reason'] == 'dependency' and 'wait' in node:
            return None
        return latest['reason']
    return None


def attach(c, items, *, ordinary=False):
    """Bind only to existing queue rows. Historical gaps are not zero waits."""
    if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_admission'").fetchone():
        return
    for item in items:
        slot = digest(item['id'])
        history = []
        last = None
        for row in c.execute("""SELECT slot,batch,attempt,reason,vote,first_at,at,active,target,models,model_cap
                   FROM flow_admission WHERE slot=? AND (batch<>'')=?
                   ORDER BY at,attempt,reason='claimed'""", (slot, ordinary)):
            if ordinary and row['reason'] == 'roster':
                last = None
                continue
            sample = public(dict(row))
            if sample is None:
                continue
            if ordinary:
                roster = row['batch']
                if (type(roster) is not str or len(roster) != 64
                        or any(ch not in '0123456789abcdef' for ch in roster)):
                    continue
                sample['batch'] = roster[:16]
            history.append(sample)
            last = sample
        if last:
            item['admission'] = last
        if history:
            item['admission_history'] = history


def ordinary_jobs(c, has_runs):
    where = " WHERE NOT EXISTS (SELECT 1 FROM flow_node n WHERE n.id=j.id)" if has_runs else ""
    rows = [dict(row) for row in c.execute("SELECT id,state,attempt,until_time FROM job j"+where)]
    attach(c, rows, ordinary=True)
    for row in rows:
        row['slot'] = digest(row.pop('id'))[:16]
        until = row.pop('until_time')
        if row['state'] == 'running' and type(until) in (int, float) and 0 <= until <= 8640000000000:
            row['until_time'] = until
    return rows


def selected(data, group):
    return group.get('revision') == data.get('revision') or bool(data.get('selected_run'))


def upstream_revisions(data):
    """A waiting pair needs both declarations before it can count for a revision."""
    from collections import defaultdict
    declared = data.get('declarations', {})
    downstream = defaultdict(set)
    for child, needs in data.get('barriers', {}).items():
        for source in needs:
            downstream[source].add(child)
    return {source: declared[source] for source, children in downstream.items()
            if declared.get(source) and all(declared.get(child) == declared[source] for child in children)}


def summary(data):
    """Count only the selected queue. Missing telemetry never means idle."""
    from collections import Counter
    waits = Counter()
    pressure = Counter()
    unknown = 0
    groups = [(g['nodes'], bool(data.get('barriers', {}).get(g['name'])))
              for g in data['groups'] if g['stage'] == 'active' and selected(data, g)]
    groups.append((data.get('ordinary', ()), False))
    for nodes, gated in groups:
        for node in nodes:
            if node.get('state') not in ('ready', 'waiting'):
                continue
            if gated or node['state'] == 'waiting':
                waits['dependency'] += 1
            elif reason := current_wait(node, data.get('now')):
                waits[reason] += 1
                if reason in ('capacity', 'model_capacity') and not node.get('wait'):
                    vote = node['admission']['vote']
                    if vote.startswith('pressure_'):
                        pressure[vote] += 1
            else:
                unknown += 1
    plans = {name for key in ('unstarted_development', 'unstarted_proposals')
             for name, plan in data.get(key, {}).items() if selected(data, plan)}
    plans.update(name for name, revision in upstream_revisions(data).items()
                 if revision == data.get('revision') or name == data.get('selected_run'))
    unstarted = len(plans.difference(g['name'] for g in data['groups']))
    no_pending = not (waits or unknown or unstarted)
    return dict(waits=dict(waits), pressure=dict(pressure), unobserved=unknown, unstarted=unstarted,
                no_pending=no_pending, idle=no_pending and data.get('active') == 0)
