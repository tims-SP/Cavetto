"""Consume a prior, verified delivery without manually editing the next recipe's revision."""
from dataclasses import replace
import json
from graph import I,Halt,identity
from delivery import verify_all
from ledger import snapshot
from rechecks import details
from field_suite import select

def green(summary,suite,expected,root=I):
    if (suite.mode!='test' or replace(expected,name=suite.name).record()!=suite.record()
        or not summary or summary.get('failed')!=[] or summary.get('skipped')!=[]):
        raise Halt('require a complete, matching primary suite')
    scope,_=details(root,suite.name,json.loads(suite.record()),summary)
    required={k:(path,topic) for k,(topic,kind,path) in select(suite.topics).items()}
    if (not required or required!=scope or summary['counts']!={'passed':len(scope)}):
        raise Halt('verification scope changed')
    return summary['evidence']['sha256']

def completed(registry,p,role):
    with snapshot(registry.db) as c:
        state=c.execute('SELECT revision,base,state FROM flow_run WHERE name=?',(p.name,)).fetchone()
        rows=c.execute('SELECT role,j.state,result FROM job j JOIN flow_node n USING(id) WHERE n.run=?',(p.name,)).fetchall()
    reports=[json.loads(r[2] or '{}') for r in rows if r[0]==role]
    if not state or tuple(state)!=(p.revision,p.base,'open') or any(r[1]!='done' for r in rows) or len(reports)!=1:
        raise Halt('delivery prerequisite not complete')
    verify_all(reports[0])
    return reports[0]

def bind(name,entry,after):
    """Every permitted intervening commit must itself be an exact reviewed handoff."""
    from recipes import registered,successor
    from station import Registry
    if not getattr(entry.source,'AUTO_PREPARE',False):return entry
    if len(after)!=1:raise Halt('one primary verification is required')
    chain=registered()
    registry=Registry()
    following=name
    testing=after[0]
    child_revision=None
    seen=set()
    proofs=[]
    touched=set()
    while True:
        if following in seen:raise Halt('circular recipe dependency')
        seen.add(following)
        owner=chain[following].source
        files=set(owner.PATHS)|set(getattr(owner,'CREATES',()))
        if not files or touched.intersection(files):raise Halt('overlapping delivery inputs')
        touched.update(files)
        parent=owner.PREVIOUS
        suite=registry.load(testing)
        if tuple(suite.after)!=(parent,) or parent not in chain:raise Halt('unexpected verification owner')
        prior=registry.load(parent)
        handoff=completed(registry,prior,'handoff')
        if prior.mode!='delivery' or (child_revision and handoff.get('local')!=child_revision):
            raise Halt('disconnected delivery chain')
        expected=successor(prior,handoff,chain[parent])
        evidence=completed(registry,suite,'aggregate')
        signature=green(evidence,suite,expected)
        proofs.append([suite.revision,identity(prior.record()),handoff['summary']['sha256'],signature])
        if prior.revision==entry.source.ANCHOR:break
        if len(prior.after)!=1 or not getattr(chain[parent].source,'AUTO_PREPARE',False):
            raise Halt('unreviewed intervening commit')
        following,testing,child_revision=parent,prior.after[0],prior.revision
    return replace(entry,bound=(proofs[0][0],identity(proofs)))
