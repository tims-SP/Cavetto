"""Run potentially slow evidence validation outside the dispatch and checkout threads."""
from tree_paths import has_workspace
from ledger import snapshot

class Routing:
    def __init__(self,after=None):
        self.after=after
        self.checked=set()
        self.observed=set()

    def stamp(self,registry,names,blocked):
        with snapshot(registry.db) as c:
            if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_node'").fetchone():
                return None
            # Capture the cursor before submitting the worker. If completions arrive
            # during validation their events cause one more pass after it returns.
            high=c.execute('SELECT max(rowid) FROM event').fetchone()[0]
            plans=c.execute('SELECT max(rowid) FROM flow_plan').fetchone()[0]
            capacity=self.after.can_retry(c) if self.after else False
        return high,plans,tuple(names),tuple(sorted((n,tuple(sorted(v.items()))) for n,v in blocked.items())),capacity

    def run(self,registry,names,blocked,*,discover,local_only):
        from recipes import followups
        from partial_review import split
        errors={}
        children=[]
        try:
            children.extend(followups(registry,names,discover=discover,checked=self.checked,errors=errors))
        except Exception as exc:
            errors['*handoff']=type(exc).__name__
        if self.after and not local_only:
            retry=tuple(self.after.deferred)
            for name in tuple(children):
                if name in self.after.targets and self.after.primary:
                    try:children.append(primary_review(registry,name))
                    except Exception as exc:errors[name+'-assessment']=type(exc).__name__
                try:children.extend(self.after.admit(registry,name))
                except Exception as exc:errors[name+'-frontier']=type(exc).__name__
            for name in retry:
                try:children.extend(self.after.retry(registry,name))
                except Exception as exc:errors[name+'-frontier']=type(exc).__name__
        if not local_only:
            for name,why in blocked.items():
                if (name in self.observed or 'incomplete' not in why.values() or
                    not (discover or name in names)):continue
                # A transient read error may be the last event in this run.
                # Retry this idempotent observation once on the routing thread.
                for attempt in range(2):
                    try:
                        children.extend(split(registry,names,{name:why},discover=discover))
                    except Exception as exc:
                        if not attempt and isinstance(exc,OSError):continue
                        errors[name+'-local']=type(exc).__name__
                    break
                self.observed.add(name)
        return tuple(dict.fromkeys(children)),errors

def primary_review(registry,name):
    """Reuse any declared assessment for this exact verification, even if paused."""
    from graph import Halt,identity,I
    from station import scoped
    from field_intake import make
    from workshop import exclusive
    p=registry.load(name)
    key='assess-'+p.revision[:10]+'-'+identity(p.record())[:12]
    expected=make(key,p)
    scoped(expected)
    with exclusive('definition-'+key),registry.pool.transaction() as c:
        rows=list(c.execute("""SELECT a.name,a.spec,a.stamp FROM flow_edge e JOIN flow_plan a ON e.child=a.name
                 WHERE e.source=? AND json_extract(a.spec,'$.mode')='assess' ORDER BY a.name""",(p.name,)))
        if len(rows)>1:raise Halt('ambiguous assessment')
        if rows:
            existing,spec,stamp=rows[0]
            review=make(existing,p)
            if spec!=review.record() or stamp!=identity(spec):raise Halt('existing assessment changed')
            registry.check_edges(c,review)
            return review.name
        if has_workspace(I,key):raise Halt('unowned assessment')
        if not registry.insert(c,expected):raise Halt('assessment conflict')
    return key

class AfterDelivery:
    """A finite foreground allowance, shared across explicitly named handoffs."""
    def __init__(self,names,groups,*,width=25,topics=(),primary=False):
        if not names or type(groups)!=int or not 1<=groups<=4 or type(width)!=int or not 1<=width<=100:
            raise ValueError('invalid post-delivery allowance')
        self.targets={n+'-verify':n for n in names}
        self.groups=groups
        self.width=width
        self.topics=tuple(topics)
        self.primary=primary
        self.reports=[]
        self.deferred={}

    def can_retry(self,connection):
        from frontier import disk_budget
        return bool(self.groups and self.deferred and disk_budget(connection,1)['admitted'])

    def retry(self,registry,name):
        """Only an earlier validated handoff can retry. Never wait for space."""
        from graph import Halt
        if not self.groups or name not in self.deferred:return ()
        with snapshot(registry.db) as c:
            if not self.can_retry(c):return ()
        parent,spec,attempts=self.deferred.pop(name)
        p=registry.load(name)
        if p.record()!=spec:raise Halt('follow-up changed before retry')
        return self.reserve(p,parent,attempts+1)

    def admit(self,registry,name):
        from graph import Halt
        if name not in self.targets or not self.groups:return ()
        parent=self.targets.pop(name)
        # Only followups() can supply this name, after validating the handoff
        # receipt, parent commit, exact diff and immutable test declaration.
        p=registry.load(name)
        if p.mode!='test' or tuple(p.after)!=(parent,):raise Halt('invalid follow-up')
        return self.reserve(p,parent,0)

    def reserve(self,p,parent,attempts):
        from frontier import frontier
        result=frontier(revision=p.revision,apply=True,topics=self.topics,width=self.width,groups=self.groups)
        self.groups-=len(result['batches'])
        capacity=result.get('capacity') or {}
        if (self.groups and result['remaining'] and attempts<4 and
            capacity.get('requested',0)>capacity.get('admitted',0)):
            self.deferred[p.name]=(parent,p.record(),attempts)
        if not self.groups:self.deferred.clear()
        self.reports.append(dict(parent=parent,revision=p.revision,added=result['added'],
            cases=sum(b['cases'] for b in result['batches']),remaining=len(result['remaining']),
            capacity=result.get('capacity'),retry=attempts))
        return result['added']

def completion(output,errors,barriers,requested,timed_out):
    """Account separately for a named delivery and the total discovery scope."""
    required=set(requested)
    def passed(name):
        item=output.get(name,{})
        return item.get('stage')=='done' and bool(item.get('counts')) and bool(item.get('summary',{}).get('passed',True))
    related={k:v for k,v in barriers.items() if k in required}
    other={k:v for k,v in barriers.items() if k not in required}
    relevant=any(n.startswith('*') or n in required or
                 any(n==p+'-verify' or n==p+'-local' for p in required) for n in errors)
    done=not (timed_out or relevant or related) and all(passed(k) for k in required)
    return dict(requested_finished=bool(done) if required else None,requested_waiting=related,
                background_waiting=other)
