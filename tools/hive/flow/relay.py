"""Advance only a finite list of registered deliveries from a certified primary suite."""
from graph import Halt,label
from ledger import snapshot
from routing import Routing
from station import declare

def validate(source,steps):
    from recipes import registered
    recipes=registered()
    if not steps or len(steps)>8 or len(set(steps))!=len(steps) or label(source) in steps:
        raise Halt('choose a bounded, distinct delivery list')
    prior=None
    for name in steps:
        item=recipes.get(label(name))
        if (not item or not getattr(item.source,'AUTO_PREPARE',False) or
            prior and item.source.PREVIOUS!=prior):
            raise Halt('unexpected delivery sequence')
        prior=name

def ready(db,name):
    with snapshot(db) as c:
        state=c.execute("""SELECT r.state,COUNT(*),
              SUM(CASE WHEN j.role='aggregate' THEN 1 ELSE 0 END),
              SUM(CASE WHEN j.state='done' THEN 1 ELSE 0 END)
              FROM flow_run r JOIN flow_node n ON n.run=r.name JOIN job j USING(id)
              WHERE r.name=? GROUP BY r.name""",(name,)).fetchone()
        return bool(state and state[0]=='open' and state[1]==state[3] and state[2]==1)

class Relay(Routing):
    def __init__(self,source,steps,after=None):
        validate(source,steps)
        super().__init__(after)
        self.current=source
        self.steps=list(steps)
        self.admitted=[]
        self.stopped=False

    def run(self,registry,names,blocked,*,discover,local_only):
        from recipes import plan
        children,errors=super().run(registry,names,blocked,discover=discover,local_only=local_only)
        if (self.stopped or not self.steps or local_only or self.current not in names
            or self.current in blocked or not ready(registry.db,self.current)):
            return children,errors
        step=self.steps[0]
        try:
            p=plan(step,(self.current,))
            # Scope, receipts, parentage and the complete primary suite are checked
            # again on attachment. A user edit is never silently rebased.
            from delivery_setup import product
            product(p.revision)
            declare(p)
        except Exception as exc:
            self.stopped=True
            errors[step+'-prerequisite']=type(exc).__name__
            return children,errors
        self.steps.pop(0)
        self.admitted.append((step,self.current,p.revision))
        self.current=step+'-verify'
        return (*children,step),errors
