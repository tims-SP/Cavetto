from pathlib import Path
I=Path(__file__).resolve().parent
s=(I/'ready-v1.txt').read_text().replace('            for j in jobs:\n                if not j.key', '''            # Workers from other batches need the persisted attempt budget to
            # recover an expired lease even if the original process disappeared.
            c.execute("CREATE TABLE IF NOT EXISTS budget(id TEXT PRIMARY KEY, attempts INTEGER NOT NULL)")
            for j in jobs:
                if not j.key''')
s=s.replace('                    raise ValueError("changed specification requires fresh task id: "+j.key)','''                    raise ValueError("changed specification requires fresh task id: "+j.key)
                c.execute("INSERT OR REPLACE INTO budget VALUES(?,?)", (j.key,j.attempts))''')
a=s.index('            for row in c.execute("SELECT * FROM job WHERE state=')
b=s.index('                c.execute("DELETE FROM writer',a)
s=s[:a]+'''            for row in c.execute("""SELECT job.id,attempt,budget.attempts FROM job
                      LEFT JOIN budget ON job.id=budget.id
                      WHERE state='running' AND until_time<=?""", (now,)).fetchall():
                key=row['id']
                # An older unknown specification cannot be retried automatically.
                state='ready' if row['attempt']<(row['attempts'] or 0) else 'blocked'
'''+s[b:]
a=s.index('            busy={r[0]')
s=s[:a]+'''            # Keep failed dependencies visible even when another job completes
            # later. A blocked edge cannot turn into an unexplainable ready row.
            blocked = {k for k in self.jobs if states[k]=='blocked'}
            while blocked:
                changed = set()
                for j in self.jobs.values():
                    failed = sorted(set(j.after) & blocked)
                    if not failed or states[j.key]!='ready':
                        continue
                    detail = json.dumps({"reason":"blocked prerequisite", "after":failed})
                    c.execute("UPDATE job SET state='blocked',result=? WHERE id=?", (detail,j.key))
                    attempt=c.execute("SELECT attempt FROM job WHERE id=?", (j.key,)).fetchone()[0]
                    self.mark(c,j.key,attempt,'blocked',detail)
                    states[j.key]='blocked'
                    changed.add(j.key)
                blocked = changed
''' +s[a:]
s=s[:s.index('    def run(self):')]+'''    def states(self):
        with self.transaction() as c:
            return {k:v for k,v in c.execute("SELECT id,state FROM job") if k in self.jobs}

    def _execute(self, claim):
        j,n,token=claim
        stop=threading.Event()
        def heartbeat():
            while not stop.wait(self.lease/3):
                if not self.renew(token):
                    return
        beat=threading.Thread(target=heartbeat,daemon=True)
        beat.start()
        try:
            try:
                value=j.fn(n)
                json.dumps(value)
            except Exception as exc:
                self.finish(claim,{"type":type(exc).__name__,"reason":str(exc)[:280]},False)
            else:
                self.finish(claim,value)
        finally:
            stop.set()
            beat.join()

    def run(self):
        if not self.jobs:
            return {}
        # Only the dispatcher waits for readiness. A single root can unlock
        # an entire dependency layer without permanently retiring idle workers.
        capacity = min(len(self.jobs), LIMIT)
        pending = set()
        signal = threading.Event()
        interval = min(0.25, self.lease/3)
        with concurrent.futures.ThreadPoolExecutor(max_workers=capacity) as executor:
            while True:
                while len(pending) < capacity:
                    claim = self.claim()
                    if claim is None:
                        break
                    pending.add(executor.submit(self._execute,claim))
                if pending:
                    done,pending=concurrent.futures.wait(
                        pending, timeout=interval if len(pending)<capacity else None,
                        return_when=concurrent.futures.FIRST_COMPLETED)
                    for future in done:
                        future.result()
                    continue
                states=self.states()
                if all(s in ('done','blocked') for s in states.values()):
                    return states
                # Other processes may own a shared write target or lease.
                signal.wait(interval)
'''
(I/'ready.py').write_text(s)
