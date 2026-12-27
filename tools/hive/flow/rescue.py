"""Recover transient read-only failures. Keep the original evidence, events and joins."""
import json
import time
from graph import Flow, Halt


def interrupted_due(c, field, row):
    """Only an unreported, first local field attempt can survive a lost worker."""
    pool = field.pool
    spec = row['spec']
    if (row['parent'] or row['result'] is not None or row['attempt'] != 1 or
            row['budget'] != 1 or spec.attempts != 1 or spec.role != row['role'] or
            pool.actions[spec.role].remote or row['id'] != pool.prefix + spec.name):
        return None
    if spec.role == 'measure':
        if spec.name not in field.files or spec.params.get('case') != spec.name:
            return None
    elif (spec.role, spec.name) != ('bundle', 'build'):
        return None
    events = c.execute("""SELECT state,note,at FROM event WHERE id=? AND attempt=1
                          ORDER BY rowid DESC LIMIT 2""", (row['id'],)).fetchall()
    if (len(events) != 2 or tuple(events[0][:2]) != ('blocked', 'lease expired') or
            tuple(events[1][:2]) != ('running', spec.role)):
        return None
    # Lease expiry fences publication. The original command might still be
    # writing to its checkout until its own hard runtime limit elapses.
    return max(row['due'], events[1]['at'] + pool.actions[spec.role].limit(spec))


def promote(p:Flow,*,keys=None,round_limit=1,field=None):
    with p.transaction() as c:
        if field is not None:
            run=p._run(c)
            if field.pool is not p or (run['revision'],run['base'])!=(field.rev,p.base):
                raise Halt('field identity changed before recovery')
            if run['state']!='open':return []
            now=time.time()
            if c.execute("""SELECT 1 FROM job JOIN flow_node USING(id)
                            WHERE run=? AND state='running' AND until_time<=?""",
                         (p.run_id,now)).fetchone():
                p.expire(c,now)
        if p._run(c)['state']!='open':
            raise ValueError('closed run')
        rows,edges,order=p._graph(c)
        ready=set()
        lifted=[]
        for k in order:
            row=rows[k]
            if row['state']!='blocked':continue
            rel=k[len(p.prefix):]
            data=json.loads(row['result'] or '{}')
            due=0
            note='prerequisite reopened'
            if any(r in ready for r in edges[k]):
                if any(rows[r]['state']=='blocked' for r in edges[k] if r not in ready):
                    continue
                latest=c.execute("SELECT note FROM event WHERE id=? ORDER BY rowid DESC LIMIT 1",(k,)).fetchone()
                if not latest or 'blocked prerequisite' not in latest[0]:continue
                state='waiting' if any(rows[r]['parent']==k for r in edges[k]) else 'ready'
            else:
                if keys is not None and rel not in keys:continue
                if field is not None:
                    due=interrupted_due(c,field,row)
                    if due is None:continue
                    note='field interruption recovery'
                else:
                    if not p.actions[row['role']].remote:continue
                    if data.get('type')!='RuntimeError' or data.get('reason') not in ('TimeoutExpired','TemporaryFailure'):
                        continue
                    rounds=c.execute("SELECT count(*) FROM event WHERE id=? AND note='transport recovery'",(k,)).fetchone()[0]
                    if rounds>=round_limit:continue
                    note='transport recovery'
                # Preserve the monotonically increasing attempt counter and explicitly grant a single retry.
                prev=c.execute('SELECT attempts FROM budget WHERE id=?',(k,)).fetchone()[0]
                if prev!=row['attempt'] or prev>=4:continue
                c.execute("UPDATE budget SET attempts=attempts+1 WHERE id=?",(k,))
                state='ready'
                lifted.append(rel)
            c.execute("UPDATE job SET state=? WHERE id=?",(state,k))
            c.execute("UPDATE flow_node SET due=? WHERE id=?",(due,k))
            p.mark(c,k,row['attempt'],state,note)
            ready.add(k)
        return lifted

if __name__=='__main__':
    from journeys import start
    import sys
    p=start()
    chosen=set(sys.argv[1:]) or None
    print('recovered',promote(p,keys=chosen),flush=True)
    states=p.run()
    from collections import Counter
    print(Counter(states.values()),flush=True)
