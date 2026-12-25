"""Prepare a bounded next suite while the current independent work is still running."""
from graph import LIMIT,Halt,label
from ledger import snapshot
from frontier import frontier,disk_budget
from agents import git,N

def demand(c,revision,field):
    # Local suites have a long build phase. Start setup once at least half of the
    # measured cases settle, or when their remaining backlog is very small.
    # Never use this heuristic to open a dependency gate.
    row=c.execute("""SELECT r.state,r.revision,COUNT(*),
        SUM(j.state IN ('done','blocked')) FROM flow_run r JOIN flow_node n ON n.run=r.name
        JOIN job j USING(id) WHERE r.name=? AND j.role='measure' GROUP BY r.name""",(field,)).fetchone()
    if not row:return 'preparing'
    status,rev,count,finished=row
    if status!='open' or rev!=revision:return 'hold'
    if not finished or (finished*2<count and count-finished>max(1,LIMIT//3)):return 'testing'
    backlog=c.execute("""SELECT count(*) FROM flow_node n JOIN job j USING(id)
        JOIN flow_run r ON n.run=r.name WHERE r.state='open' AND r.revision=?
        AND j.role IN ('assess','refute','design','challenge','develop','review')
        AND j.state IN ('ready','running')""",(revision,)).fetchone()[0]
    if backlog>LIMIT+max(1,LIMIT//2):return 'enough'
    return 'admit' if disk_budget(c,1)['admitted'] else 'storage'

class Pipeline:
    def __init__(self,router,count,width,topics,selection=None,*,workers=None):
        if type(count)!=int or not 1<=count<=3:raise ValueError('one to three additional groups')
        if workers is not None and (type(workers)!=int or not 1<=workers<=LIMIT):
            raise ValueError('invalid worker count')
        self.workers=workers
        self.router=router
        self.remaining=count
        self.width=width
        self.topics=tuple(topics)
        self.revision=self.field=None
        self.reports=[]
        self.status='awaiting'
        self.consumed=0
        if selection:self.seed(selection)

    def seed(self,selection):
        if not selection.get('added'):return
        field,review=selection['added']
        if not label(field).startswith('field-') or label(review)!='assess-'+field[6:]:
            raise Halt('expected one field and its assessment')
        self.revision=selection['revision']
        self.field=field
        self.status='preparing'
        if not selection['remaining']:self.remaining=0;self.status='covered'

    def stamp(self,registry,names,blocked):
        stamp=self.router.stamp(registry,names,blocked)
        if not self.remaining or not self.field:return stamp
        with snapshot(registry.db) as c:
            space=bool(disk_budget(c,1)['admitted'])
        return (stamp,self.field,space)

    def run(self,registry,names,blocked,*,discover,local_only):
        children,errors=self.router.run(registry,names,blocked,discover=discover,local_only=local_only)
        if local_only or not self.remaining:return children,errors
        try:
            if self.router.after:
                pending=self.router.after.reports[self.consumed:]
                for report in pending:self.seed(report)
                self.consumed+=len(pending)
            if (not self.remaining or not self.field or self.field not in names or self.field in blocked):
                return children,errors
            with snapshot(registry.db) as c:self.status=demand(c,self.revision,self.field)
            if self.status!='admit':return children,errors
            if git(N,'rev-parse','HEAD')!=self.revision or git(N,'status','--porcelain'):
                self.status='moved'
                self.remaining=0
                return children,errors
            result=frontier(revision=self.revision,apply=True,width=self.width,topics=self.topics,groups=1,workers=self.workers)
            self.reports.append(dict(revision=self.revision,after=self.field,added=result['added'],
                cases=sum(t['cases'] for t in result['batches']),remaining=len(result['remaining']),
                capacity=result.get('capacity')))
            if not result['added']:
                self.status='storage' if result['remaining'] else 'covered'
                if self.status=='covered':self.remaining=0
                return children,errors
            self.remaining-=1
            self.seed(result)
            if not self.remaining and self.status!='covered':self.status='limit'
            return (*children,*result['added']),errors
        except Exception as exc:
            self.remaining=0
            self.status='stopped'
            errors['*refill']=type(exc).__name__
            return children,errors
