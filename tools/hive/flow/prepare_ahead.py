"""Warm only immutable master/worker plans, never production evidence or model work."""
import time
from graph import Halt
from ledger import snapshot
from workshop import exclusive

def terminal_gap(c, source):
    # A skipped local measure can still recover through Linux. Once it has
    # spawned a device or failure record, only an advisory may be possible.
    return c.execute("""SELECT 1 FROM flow_node n JOIN job j USING(id)
        WHERE n.run=? AND j.role IN ('device','outcome') LIMIT 1""", (source,)).fetchone()

def select(registry,requested,attached,blocked,attempted,discover=False):
    candidates={k:next(iter(v)) for k,v in blocked.items() if k not in attempted and (discover or k in requested)
                and len(v)==1 and 'pending' in v.values() and next(iter(v)) in attached}
    if not candidates:return []
    with snapshot(registry.db) as c:
        # No warming of previously started, suspended, superseded or failed work.
        options={r[0] for r in c.execute("""SELECT p.name FROM flow_plan p
             JOIN flow_edge e ON e.child=p.name JOIN flow_run u ON u.name=e.source
             LEFT JOIN flow_run a ON a.name=p.name
             WHERE u.state='open' AND a.name IS NULL AND json_extract(p.spec,'$.mode')='assess'
             AND NOT EXISTS (SELECT 1 FROM flow_node n JOIN job j USING(id)
                    WHERE n.run=u.name AND j.state='blocked')
             AND EXISTS (SELECT 1 FROM flow_node n JOIN job j USING(id)
                    WHERE n.run=u.name AND j.state IN ('ready','waiting','running'))""")}
        return [(k,candidates[k]) for k in sorted(options.intersection(candidates))
                if not terminal_gap(c,candidates[k])]

def prepare(registry,name,parent_name):
    from field_intake import make
    from assessment_gate import prepare as warm
    from graph import identity,requirements
    start=time.time()
    with exclusive('definition-'+name):
        parent=registry.load(parent_name)
        p=make(name,parent)
        with snapshot(registry.db) as c:
            row=c.execute('SELECT spec,stamp FROM flow_plan WHERE name=?',(name,)).fetchone()
            if not row or tuple(row)!=(p.record(),identity(p.record())):raise Halt('unverified assessment contract')
            registry.check_edges(c,p)
            if requirements(c,name)!={parent_name:'pending'}:return 'deferred'
            if terminal_gap(c,parent_name):return 'deferred'
            if c.execute('SELECT 1 FROM flow_run WHERE name=?',(name,)).fetchone():return 'deferred'
        warm(p,parent)
        # Actual evidence verification and the dependency gate are only in Station.build.
        return dict(seconds=round(time.time()-start,3),prepared_at=time.time())
