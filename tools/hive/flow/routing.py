"""Run potentially slow evidence validation outside the dispatch and checkout threads."""
from tree_paths import has_workspace
from ledger import snapshot

def overlaps_cases(cases,occupied=()):
    """Check whole-file aliases in both directions, allowing distinct regions."""
    from source_regions import parent
    chosen=set(cases)
    return (not chosen.isdisjoint(occupied)
            or any(parent(key) in occupied or (parent(key)!=key and parent(key) in chosen) for key in chosen)
            or any(parent(key) in chosen for key in occupied))

class DevelopmentFeed:
    """Follow a finite list while the named development station has work."""
    after=None

    def __init__(self,registry,names,follow,*,notify=None,source_only=False):
        from graph import Halt,label
        self.source_only=source_only
        initial=tuple(dict.fromkeys(names))
        # A plain name still follows a separately registered plan. An explicit
        # case list authorizes a fresh draft reservation, never an entire topic.
        self.inline={}
        followers={}
        for spec in follow:
            name,sep,selection=spec.partition('=')
            if name in self.inline or (sep and (not source_only or name in followers)):
                raise Halt('use one fresh NAME=CASE[,CASE] per source-only follow-up')
            if sep:
                self.inline[name]=tuple(dict.fromkeys(label(key) for key in selection.split(',')))
                if overlaps_cases(self.inline[name]):raise Halt('conflicting development scope: '+name)
            followers[name]=None
        self.follow=tuple(followers)
        if not initial or not self.follow or any(len(label(name))>54 for name in self.follow):
            raise Halt('expected named implementation batches')
        if set(initial).intersection(self.follow):raise Halt('duplicate implementation batch')
        self.db=registry.db
        self.initial=initial
        self.notify=notify
        self.pending=()
        self.topics=set()
        self.cases=set()
        self.whole=set()
        self.reasons=dict.fromkeys(self.follow,'not_registered')
        self.version=None
        self.bound={}
        with snapshot(registry.db) as c:
            for name in initial:
                plan=registry.registered(c,name)
                self.bound[name]=plan
                version=(plan.revision,plan.base)
                if plan.mode!='develop' or plan.after or (self.version and version!=self.version):
                    raise Halt('expected implementation batches on one revision and base')
                if plan.source_only!=self.source_only:
                    raise Halt('use the registered development mode')
                if self.overlaps(plan):raise Halt('overlapping implementation scope')
                self.version=version
                self.topics.update(plan.topics)
                self.cases.update(plan.cases)
                if not plan.cases:self.whole.update(plan.topics)
            if self.source_only:
                reserved=set(self.cases)
                for name in self.follow:
                    if not c.execute('SELECT 1 FROM flow_plan WHERE name=?',(name,)).fetchone():
                        if self.inline and name not in self.inline:
                            raise Halt('register plain names before combining with inline cases')
                        continue
                    if name in self.inline:raise Halt('use a fresh name or follow the existing batch by name')
                    plan=registry.registered(c,name)
                    self.bound[name]=plan
                    if (plan.mode!='develop' or not plan.source_only or plan.after
                            or (plan.revision,plan.base)!=self.version
                            or not self.topics.issuperset(plan.topics) or self.overlaps(plan,reserved)):
                        raise Halt('invalid source-only development follow-up')
                    reserved.update(plan.cases)
        if self.topics==self.whole:raise Halt('--follow-develop needs a case-limited starting batch')

    def reserve_sources(self,registry):
        """After provider admission, seal every approved case before the first claim."""
        if not self.inline:return
        from contextlib import ExitStack
        from time import time
        from capacity import current
        from development import plan,snapshot as check_revision
        from frontier import declarations
        from graph import Halt
        from station import I,scoped
        from workshop import exclusive
        if registry.db!=self.db:raise Halt('development registry changed')
        revision,base=self.version
        for seed in self.bound.values():scoped(seed)
        children=[plan(name,revision,sorted(self.topics),cases=cases,source_only=True)
                  for name,cases in self.inline.items()]
        with ExitStack() as locks:
            for name in sorted(self.inline):
                locks.enter_context(exclusive('definition-'+name))
                if has_workspace(I,name):raise Halt('choose a fresh batch name')
            for child in children:scoped(child)
            with registry.pool.transaction() as c:
                # A pause or another controller can win while scopes are being
                # resolved. Include reserved and paused owners, not just jobs.
                if not current(c,time()):raise Halt('development admission paused')
                runs=c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone()
                for name,seed in self.bound.items():
                    if registry.registered(c,name).record()!=seed.record():
                        raise Halt('development definition changed')
                    # A paused successor retains its scope. The pending feed
                    # will attach it only if the operator resumes it.
                    if name in self.initial and runs and c.execute(
                            "SELECT 1 FROM flow_run WHERE name=? AND state!='open'",(name,)).fetchone():
                        raise Halt('inactive development batch')
                whole,occupied=set(),set()
                for owner in declarations(c,revision,base,'develop'):
                    if owner.cases:occupied.update(owner.cases)
                    else:whole.update(owner.topics)
                for child in children:
                    chosen=set(child.cases)
                    if (child.mode!='develop' or not child.source_only or child.after or not chosen
                            or (child.revision,child.base)!=self.version or not self.topics.issuperset(child.topics)
                            or whole.intersection(child.topics) or overlaps_cases(chosen,occupied)):
                        raise Halt('conflicting development scope: '+child.name)
                    if not registry.insert(c,child):raise Halt('batch already registered')
                    occupied.update(chosen)
                # Waiting for the writer may have spanned a checkout change.
                check_revision(revision)

    def overlaps(self,plan,reserved=None):
        return (overlaps_cases(plan.cases,self.cases if reserved is None else reserved)
                or self.whole.intersection(plan.topics)
                or (not plan.cases and self.topics.intersection(plan.topics)))

    def stamp(self,registry,names,blocked):
        # Never wake the decision thread on unrelated lease activity. A paused
        # batch may become runnable without its sealed declaration changing.
        import json
        remaining=set(self.follow).difference(names)
        if not remaining:return None
        with snapshot(registry.db) as c:
            registered=tuple(map(tuple,c.execute("""SELECT name,stamp FROM flow_plan
                WHERE name IN (SELECT value FROM json_each(?)) ORDER BY name""",
                (json.dumps(sorted(remaining)),))))
        # Station serializes stamp/run pairs. Route exactly this observation:
        # rereading pending in the worker could drop a pause/resume transition.
        self.pending=tuple(registry.pending(only=remaining,
            **({'source_only':True} if self.source_only else {}))) if registered else ()
        return registered,self.pending

    def run(self,registry,names,blocked,*,discover,local_only):
        from graph import Halt
        if discover or local_only:raise Halt('implementation feed requires named model work')
        remaining=set(self.follow).difference(names)
        pending=set(self.pending)
        children=[]
        with snapshot(registry.db) as c:
            for name in self.follow:
                if name not in remaining:continue
                if not c.execute('SELECT 1 FROM flow_plan WHERE name=?',(name,)).fetchone():continue
                try:plan=registry.registered(c,name)
                except (Halt,ValueError,TypeError,KeyError):
                    self.reasons[name]='invalid_registration'
                    continue
                if plan.mode!='develop' or plan.after:reason='not_development'
                elif plan.source_only!=self.source_only:reason='different_development_mode'
                elif (plan.revision,plan.base)!=self.version:reason='different_revision_or_base'
                elif not self.topics.issuperset(plan.topics):reason='outside_topics'
                elif self.overlaps(plan):reason='overlap'
                elif name not in pending:reason='not_pending'
                else:
                    # Reserve the case before considering the next sibling.
                    # Station.prepare still verifies the full contract and both
                    # preflight seats. Only Fleet can claim an individual job.
                    self.cases.update(plan.cases)
                    self.reasons.pop(name,None)
                    children.append(name)
                    continue
                self.reasons[name]=reason
        if self.notify:
            try:self.notify(dict(selected=children,remaining=dict(self.reasons)))
            except OSError:pass  # A closed status stream cannot consume a reservation.
        return tuple(children),{}

    def report(self,result):
        attached={name:result['batches'][name]['stage'] for name in self.follow if name in result['batches']}
        startup=set(self.initial).difference(result['batches'])
        fallback='timed_out' if result['timed_out'] else 'checkout_failed'
        remaining={name:fallback if startup else self.reasons.get(name,fallback)
                   for name in self.follow if name not in attached}
        return dict(attached=attached,unattached=len(remaining),remaining=remaining)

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
