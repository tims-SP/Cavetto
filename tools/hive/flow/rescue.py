"""Recover transient read-only failures. Keep the original evidence, events and joins."""
import json
import sqlite3
import time
from graph import Flow, Result, I, encode, label

def promote(p:Flow,*,keys=None,round_limit=1):
    with p.transaction() as c:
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
            if any(r in ready for r in edges[k]):
                if any(rows[r]['state']=='blocked' for r in edges[k] if r not in ready):
                    continue
                latest=c.execute("SELECT note FROM event WHERE id=? ORDER BY rowid DESC LIMIT 1",(k,)).fetchone()
                if not latest or 'blocked prerequisite' not in latest[0]:continue
                state='waiting' if any(rows[r]['parent']==k for r in edges[k]) else 'ready'
            else:
                if keys is not None and rel not in keys:continue
                if not p.actions[row['role']].remote:continue
                if data.get('type')!='RuntimeError' or data.get('reason') not in ('TimeoutExpired','TemporaryFailure'):
                    continue
                rounds=c.execute("SELECT count(*) FROM event WHERE id=? AND note='transport recovery'",(k,)).fetchone()[0]
                if rounds>=round_limit:continue
                # Preserve the monotonically increasing attempt counter and explicitly grant a single retry.
                prev=c.execute('SELECT attempts FROM budget WHERE id=?',(k,)).fetchone()[0]
                if prev!=row['attempt'] or prev>=4:continue
                c.execute("UPDATE budget SET attempts=attempts+1 WHERE id=?",(k,))
                state='ready'
                lifted.append(rel)
            c.execute("UPDATE job SET state=? WHERE id=?",(state,k))
            c.execute("UPDATE flow_node SET due=0 WHERE id=?",(k,))
            p.mark(c,k,row['attempt'],state,'transport recovery' if rel in lifted else 'prerequisite reopened')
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
